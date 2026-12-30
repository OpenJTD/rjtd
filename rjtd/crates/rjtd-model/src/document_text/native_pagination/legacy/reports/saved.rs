//! Some 0909 arrays end in a reset after only the first few pages. Do not
//! consume spare capacity, the reset itself or its operand as positive rows.
use super::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas};

pub(super) struct SavedPage {
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) top: u32,
    pub(super) bottom: u32,
}
pub(super) struct Prefix {
    pub(super) lines: Vec<ShanaiLanLineMarkInterval>,
    pub(super) pages: Vec<SavedPage>,
}

fn page_count(bytes: &[u8], stride: u32) -> Option<usize> {
    let n = read_be32_at(bytes, 0)?;
    if read_be32_at(bytes, 4)? != stride || read_be32_at(bytes, 8)?.checked_add(1)? != n {
        return None;
    }
    usize::try_from(n.checked_sub(1)?).ok()
}

impl Prefix {
    pub(super) fn read(
        line: &[u8],
        mark: &[u8],
        paper: &[u8],
        body: &[u8],
        sheet: &Sheet,
    ) -> Option<Self> {
        if line.get(..8)? != [9, 9, 0, 0, 0, 1, 0, 0] {
            return None;
        }
        let view = LineMarkDeltas::new(line);
        let count = view.complete_count()?.checked_sub(2)?;
        let mut lines: Vec<_> = view.intervals().collect();
        if count == 0 || lines.len() != count || read_be32_at(line, 14)? as usize != count - 1 {
            return None;
        }
        let (reset, 3 | 11) = view.record(count)? else {
            return None;
        };
        let (tail @ (0 | 1), 0 | 2) = view.record(count + 1)? else {
            return None;
        };
        for r in &mut lines {
            r.unit_start = r.unit_start.checked_sub(BASE_UNIT)?;
            r.unit_end = r.unit_end.checked_sub(BASE_UNIT)?;
            if r.unit_end >= body.len() / 2
                || !matches!(r.flag_word, 0 | 2 | 3 | 11 | 0x80 | 0x82 | 0x8002 | 0x8003)
                || (r.flag_word & 0x80 != 0) != (read_be16_at(body, 2 * r.unit_end - 2)? == 12)
            {
                return None;
            }
        }
        let end = lines.last()?;
        // A reset can be stale. Only an independent hard break at the
        // checked end of the last saved page permits ignoring its magnitude.
        if reset >= 0
            || (i64::from(reset) + i64::from(tail) + 1 + end.unit_end as i64 != 0
                && end.flag_word & 0x80 == 0)
        {
            return None;
        }
        let n = page_count(mark, 16)?;
        if n == 0 || n > count || n != page_count(paper, 12)? {
            return None;
        }
        let mut pages = Vec::new();
        let mut next = 0;
        for i in 0..=n {
            let m = mark.get(12 + i * 84..12 + (i + 1) * 84)?;
            let p = paper.get(12 + i * 8..12 + (i + 1) * 8)?;
            let first = read_be32_at(m, 8)? as usize;
            let last = read_be32_at(m, 12)? as usize;
            if read_be32_at(m, 0)? as usize != i
                || read_be32_at(p, 0)? as usize != i
                || !matches!(read_be32_at(p, 4)?, 0x10000 | 0x10010)
                || !matches!(read_be32_at(m, 4)?, 0x10000 | 0x10100 | 0x10200)
                || first != next
            {
                return None;
            }
            if i == n {
                if first != count || last != count {
                    return None;
                }
                break;
            }
            if last < first
                || last >= count
                || lines[first..=last].iter().enumerate().any(|(j, r)| {
                    (r.flag_word & 1 != 0) != (j == 0)
                        || (r.flag_word & 0x80 != 0 && first + j != last)
                })
            {
                return None;
            }
            let top = read_be32_at(m, 16)?;
            let bottom = read_be32_at(m, 50)?;
            if top > bottom
                || bottom.checked_add(u32::from(read_be16_at(m, 54)?))? > sheet.body_height
                || read_be16_at(m, 38)? != sheet.font
            {
                return None;
            }
            pages.push(SavedPage {
                first,
                last,
                top,
                bottom,
            });
            next = last + 1;
        }
        if read_be32_at(line, 10)? as usize != pages.last()?.first {
            return None;
        }
        Some(Self { lines, pages })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_report_prefix_ends_before_reset_and_ignores_unused_capacity() {
        let sheet = Sheet {
            layout: PageLayout::default(),
            middle: None,
            columns: 1,
            paper_width: 21000,
            left: 1500,
            top: 1000,
            body_width: 18000,
            body_height: 25000,
            gap: 0,
            font: 320,
            pitch: 400,
            view_grid: None,
        };
        let bytes = |v: &[u16]| {
            v.iter()
                .copied()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>()
        };
        let mut line = bytes(&[
            0x909, 0, 1, 0, 4, 0, 0, 0, 1, 2, 3, 2, 2, 0xfffb, 3, 0, 0, 19, 2,
        ]);
        let mut mark = vec![0u8; 12 + 84 * 2];
        let paper = bytes(&[0, 2, 0, 12, 0, 1, 0, 0, 1, 16, 0, 1, 1, 0]);
        for (i, v) in [
            (0, 2u32),
            (4, 16),
            (8, 1),
            (16, 0x10000),
            (24, 1),
            (62, 400),
            (96, 1),
            (100, 0x10000),
            (104, 2),
            (108, 2),
        ] {
            mark[i..i + 4].copy_from_slice(&v.to_be_bytes());
        }
        mark[50..52].copy_from_slice(&320u16.to_be_bytes());
        let body = bytes(&[65, 10, 66, 10, 67, 10]);
        let good = Prefix::read(&line, &mark, &paper, &body, &sheet).unwrap();
        assert_eq!(good.pages.len(), 1);
        assert_eq!(good.lines.len(), 2);
        assert_eq!(good.lines[1].unit_end, 4);
        for i in 0..34 {
            assert!(Prefix::read(&line[..i], &mark, &paper, &body, &sheet).is_none());
        }
        line[27] = 0xfa;
        assert!(Prefix::read(&line, &mark, &paper, &body, &sheet).is_none());
        line[25] = 0x82;
        let hard = bytes(&[65, 10, 66, 12, 67, 10]);
        assert!(Prefix::read(&line, &mark, &paper, &body, &sheet).is_none());
        assert!(Prefix::read(&line, &mark, &paper, &hard, &sheet).is_some());
        mark[107] = 3;
        assert!(Prefix::read(&line, &mark, &paper, &hard, &sheet).is_none());
    }
}
