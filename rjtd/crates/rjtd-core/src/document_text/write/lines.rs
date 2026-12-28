use super::*;
use crate::layout_mark::line_mark::{
    BASE_UNIT, HEADER_BYTES, LineMarkDeltas, LineMarkInterval, RECORD_BYTES,
};
use crate::layout_mark::{PageMarkFamily, parse_page_mark};

struct PageRows {
    starts: Vec<usize>,
    capacity: usize,
}

impl PageRows {
    // Only use the stored row slots if they independently explain every
    // original page-start flag. Keep the original geometry and spare slots.
    fn checked(raw: &[u8], lines: &[LineMarkInterval]) -> Option<Self> {
        let page = parse_page_mark(raw).ok()?;
        let entries = page.entries();
        let count = page.header().count_value() as usize;
        if page.family() != PageMarkFamily::Fixed84
            || page.header().last_index_value() as usize != entries.len().checked_sub(1)?
            || (count != entries.len() && count != entries.len() - 1)
        {
            return None;
        }
        let mut starts = Vec::with_capacity(entries.len());
        let mut capacity = 0;
        for (i, entry) in entries.iter().enumerate() {
            let start = entry.line_start()? as usize;
            let end = entry.line_end()? as usize;
            if entry.index()? as usize != i
                || entry.flags()? != 0x10000
                || start != capacity
                || end < start
            {
                return None;
            }
            starts.push(start);
            capacity = end.checked_add(1)?;
        }
        if lines.len() > capacity
            || lines.iter().enumerate().any(|(i, l)| {
                l.flag_word & !3 != 0 || (l.flag_word & 1 != 0) != starts.binary_search(&i).is_ok()
            })
        {
            return None;
        }
        Some(Self { starts, capacity })
    }
}

impl RewrittenDocumentText {
    /// Rebase checked LineMark offsets and recognized negative resets.
    /// Preserve stored wraps, flags, capacity and page information wherever
    /// possible. This does not measure glyphs or recompute pagination.
    pub fn rebase_line_mark(&self, data: &[u8], limit: usize) -> Result<Vec<u8>> {
        self.rebase_line_mark_with_pages(data, None, limit)
    }

    /// Reapply page-start bits for literal bodies with consistent fixed
    /// PageMark ranges. Never invent more page slots or move a forced break.
    pub fn rebase_line_mark_with_pages(
        &self,
        data: &[u8],
        page: Option<&[u8]>,
        limit: usize,
    ) -> Result<Vec<u8>> {
        check_limit(data.len(), limit)?;
        if let Some(bytes) = page {
            check_limit(bytes.len(), limit)?;
        }
        if self.shifts.iter().all(|s| s.old.len() == s.new.len())
            && self.new_breaks == self.removed_breaks
            && self.surrogate_interiors.is_empty()
        {
            return Ok(data.to_vec());
        }
        let unsupported = || Error::Unsupported("unrecognized saved LineMark intervals");
        let marks = LineMarkDeltas::new(data);
        let n = marks.complete_count().ok_or_else(unsupported)?;
        if matches!(data.get(..8), Some([9, 8 | 9 | 20, 0, 0, 0, 1, 0, 0])) {
            let prefix = marks.intervals().collect::<Vec<_>>();
            return self.rebase_legacy(data, marks, &prefix);
        }
        // A validated 16-bit reset can look like a positive row once the
        // body exceeds 32766 units. Check both counts and the full extent.
        let reset_for = |units: usize| (units as i16).wrapping_neg().wrapping_sub(2);
        let (reset, flag) = marks.record(n - 1).ok_or_else(unsupported)?;
        // Some control-bearing bodies reset on visible units. Match only
        // an exact original count, leaving unrelated terminal values intact.
        let adjusted_reset = if flag == 2 && reset == reset_for(self.old_units) {
            Some(reset_for(self.new_units))
        } else {
            self.visible_units
                .filter(|(old, _)| flag == 2 && reset == reset_for(*old))
                .map(|(_, new)| reset_for(new))
        };
        let prefix = marks.intervals().take(n - 1).collect::<Vec<_>>();
        if reset >= 0 && (adjusted_reset.is_none() || data[10..14] != (n as u32).to_be_bytes())
            || !data.starts_with(&[9, 21, 0, 0, 0, 1, 0, 0])
            || n != prefix.len() + 1
            || data.len() != HEADER_BYTES + RECORD_BYTES * n
            || data[14..18] != (prefix.len() as u32).to_be_bytes()
            || prefix
                .last()
                .is_none_or(|r| r.unit_end - BASE_UNIT != self.old_units + 1)
        {
            return Err(unsupported());
        }
        let literal = self.visible_units == Some((self.old_units, self.new_units));
        let slots = page
            .filter(|_| literal)
            .and_then(|p| PageRows::checked(p, &prefix));
        let has_later_pages = prefix.iter().skip(1).any(|line| line.flag_word & 1 != 0);
        let mut starts = std::collections::BTreeMap::new();
        for mut line in prefix {
            let old = line.unit_start - BASE_UNIT;
            if slots.is_some() {
                line.flag_word &= !1;
            }
            if self.removed_breaks.binary_search(&old).is_ok() {
                if line.flag_word != 2 {
                    return Err(unsupported());
                }
                continue;
            }
            let inside = self.shifts.partition_point(|s| s.old.end <= old);
            let next = if old == 0 {
                0
            } else if let Some(s) = self.shifts.get(inside)
                && s.old.start < old
                && s.old.len() != s.new.len()
            {
                if line.flag_word != 0 {
                    return Err(unsupported());
                }
                continue;
            } else if let Some(s) = inside.checked_sub(1).and_then(|i| self.shifts.get(i))
                && s.old.is_empty()
                && old == s.old.start
                && line.flag_word != 0
            {
                s.new.start
            } else {
                Shift::boundary(&self.shifts, old)?
            };
            if self.surrogate_interiors.binary_search(&next).is_ok() {
                return Err(Error::Unsupported("saved line splits a surrogate pair"));
            }
            if let Some(previous) = starts.insert(next, line.flag_word) {
                if line.flag_word != 0 {
                    return Err(unsupported());
                }
                starts.insert(next, previous);
            }
        }
        for &pos in &self.new_breaks {
            if !matches!(starts.insert(pos, 2), None | Some(0 | 2)) {
                return Err(unsupported());
            }
        }
        let count = starts.len() + 1;
        if let Some(slots) = slots {
            if starts.len() > slots.capacity {
                return Err(Error::Unsupported(
                    "edit exceeds saved JTD page row capacity",
                ));
            }
            for (i, flag) in starts.values_mut().enumerate() {
                if slots.starts.binary_search(&i).is_ok() {
                    *flag |= 1;
                }
            }
        } else if count != n && (has_later_pages || (literal && page.is_some())) {
            return Err(Error::Unsupported(
                "cannot verify JTD page starts after row changes",
            ));
        }
        let size = HEADER_BYTES + count * RECORD_BYTES;
        check_limit(size, limit)?;
        let mut out = data[..HEADER_BYTES].to_vec();
        if count != n {
            if data[10..14] != (n as u32).to_be_bytes() || count > u16::MAX as usize {
                return Err(unsupported());
            }
            out[6..10].copy_from_slice(&(count as u32).to_be_bytes());
            out[10..14].copy_from_slice(&(count as u32).to_be_bytes());
            out[14..18].copy_from_slice(&((count - 1) as u32).to_be_bytes());
        }
        let mut rows = starts.into_iter().peekable();
        while let Some((pos, flag)) = rows.next() {
            let end = rows.peek().map_or(self.new_units + 1, |r| r.0);
            let length = end
                .checked_sub(pos)
                .and_then(|n| i16::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(unsupported)?;
            out.extend(length.to_be_bytes());
            out.extend(flag.to_be_bytes());
        }
        out.extend(&data[data.len() - RECORD_BYTES..]);
        if let Some(value) = adjusted_reset {
            if value >= 0 && out[10..14] != (count as u32).to_be_bytes() {
                return Err(unsupported());
            }
            out[size - 4..size - 2].copy_from_slice(&value.to_be_bytes());
        }
        if LineMarkDeltas::new(&out)
            .intervals()
            .take(count - 1)
            .map(|r| r.delta())
            .sum::<usize>()
            != self.new_units + 1
        {
            return Err(unsupported());
        }
        Ok(out)
    }

    // Older saved arrays may only cover a prefix. A negative delta back
    // to -1 followed by an absolute end is distinct from another text row.
    // Do not consume spare records beyond the declared count.
    fn rebase_legacy(
        &self,
        data: &[u8],
        marks: LineMarkDeltas<'_>,
        rows: &[LineMarkInterval],
    ) -> Result<Vec<u8>> {
        let unsupported = || Error::Unsupported("unverified legacy LineMark reset or row change");
        let count = marks.complete_count().ok_or_else(unsupported)?;
        let total = rows.last().ok_or_else(unsupported)?.unit_end - BASE_UNIT;
        let (reset, flag) = marks.record(rows.len()).ok_or_else(unsupported)?;
        let full = total == self.old_units + 1 && count == rows.len() + 1;
        let partial =
            total <= self.old_units && count == rows.len() + 2 && matches!(flag, 1 | 3 | 11);
        if (!full && !partial)
            || i64::from(reset) != -(total as i64 + 1)
            || data[14..18] != ((rows.len() - usize::from(partial)) as u32).to_be_bytes()
            || !self.new_breaks.is_empty()
            || !self.removed_breaks.is_empty()
        {
            return Err(unsupported());
        }
        let mut out = data.to_vec();
        let mut last = 0;
        for row in rows {
            let end = row.unit_end - BASE_UNIT;
            let mut next = Shift::boundary(&self.shifts, end)?;
            if let Some(s) = self
                .shifts
                .get(self.shifts.partition_point(|s| s.old.start < end))
                && s.old.start == end
                && s.old.is_empty()
            {
                next = s.new.start;
            }
            if self.surrogate_interiors.binary_search(&next).is_ok() {
                return Err(Error::Unsupported("legacy line splits a surrogate pair"));
            }
            let delta = next
                .checked_sub(last)
                .and_then(|n| i16::try_from(n).ok())
                .filter(|d| *d > 0)
                .ok_or_else(unsupported)?;
            let pos = HEADER_BYTES + row.record_index * RECORD_BYTES;
            out[pos..pos + 2].copy_from_slice(&delta.to_be_bytes());
            last = next;
        }
        let pos = HEADER_BYTES + rows.len() * RECORD_BYTES;
        let value = i16::try_from(-(last as i64 + 1)).map_err(|_| unsupported())?;
        out[pos..pos + 2].copy_from_slice(&value.to_be_bytes());
        if partial {
            let (absolute, flags) = marks.record(count - 1).ok_or_else(unsupported)?;
            match (absolute, flags) {
                (0 | 1, 0 | 2) => {}
                (v, 2)
                    if v > 1 && (v as usize) > total + 1 && (v as usize) <= self.old_units + 2 =>
                {
                    let end = Shift::boundary(&self.shifts, v as usize - 1)?;
                    if end <= last {
                        return Err(unsupported());
                    }
                    let value = i16::try_from(end + 1).map_err(|_| unsupported())?;
                    out[pos + 4..pos + 6].copy_from_slice(&value.to_be_bytes());
                }
                _ => return Err(unsupported()),
            }
        }
        Ok(out)
    }
}
