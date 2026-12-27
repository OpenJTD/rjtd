//! Parse the ordered QLST text with the shared record scanner. Coordinates
//! here are temporary logical offsets. Styles always use physical offsets.
use super::*;
use rjtd_core::document_text::{document_text_qlst_spans, map_document_text_content};

pub(super) struct Run<'a> {
    pub(super) paragraph: usize,
    pub(super) offset: usize,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) physical: usize,
    pub(super) text: &'a str,
}

pub(super) struct Body<'a> {
    pub(super) bytes: Vec<u8>,
    pub(super) bases: Vec<(usize, usize)>,
    pub(super) runs: Vec<Run<'a>>,
    pub(super) rows: Vec<Row>,
}

impl<'a> Body<'a> {
    pub(super) fn read(doc: &'a Document) -> Option<Self> {
        let data = raw_stream_bytes(doc, "/DocumentText")?;
        let spans = document_text_qlst_spans(data)?;
        let mut bytes = Vec::new();
        let mut bases = Vec::new();
        for span in &spans {
            bases.push(bytes.len() / 2);
            bytes.extend_from_slice(data.get(span.byte_start()..span.byte_end())?);
        }
        let mut runs = Vec::new();
        for (paragraph, offset, span, text) in source_runs(doc, true)? {
            let physical = span.unit_start();
            let i = spans.partition_point(|s| s.unit_end() <= physical);
            let part = spans.get(i)?;
            if span.unit_end() > part.unit_end() {
                return None;
            }
            let start = bases[i] + physical.checked_sub(part.unit_start())?;
            let end = start + (span.unit_end() - physical);
            runs.push(Run {
                paragraph,
                offset,
                start,
                end,
                physical,
                text,
            });
        }
        // Reassemble frames split by intervening style data. Never publish
        // their logical offsets as ranges in the original DocumentText.
        let flow =
            DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text_content(&bytes));
        let visible = flow
            .events()
            .iter()
            .filter(|e| {
                matches!(
                    e.kind(),
                    DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
                )
            })
            .flat_map(|e| e.text().chars())
            .filter(|c| *c != '\n');
        if runs.is_empty() || !visible.eq(runs.iter().flat_map(|r| r.text.chars())) {
            return None;
        }
        let rows = rows(&flow)?;
        let bases = bases
            .into_iter()
            .zip(spans.iter().map(|s| s.unit_start()))
            .collect();
        Some(Self {
            bytes,
            bases,
            runs,
            rows,
        })
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Cell {
    pub(super) start: usize,
    pub(super) left: u16,
    pub(super) right: u16,
    pub(super) align: u16,
}

#[derive(Default)]
pub(super) struct Row {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) hard: bool,
    pub(super) section: Option<u16>,
    pub(super) grid: Option<u16>,
    pub(super) grid_fields: Option<std::ops::Range<usize>>,
    pub(super) anchors: Vec<(usize, u16)>,
    pub(super) cells: Vec<Cell>,
    pub(super) indent: NativeParagraphAttributes,
    pub(super) pitch: Option<(u16, u16)>,
    pub(super) align: u16,
    header: bool,
}

impl Row {
    fn header(&mut self, e: &DocumentTextFlowEvent) -> Option<()> {
        self.header = true;
        if e.raw_words() == [28, 16, 10, 0, 65535, 0, 10, 0, 16, 31] {
            return Some(());
        }
        let w = e.verified_row_words()?;
        let items = w.get(4..w.len().checked_sub(6)?)?;
        let mut i = 0;
        while i < items.len() {
            let tag = items[i];
            let end = i + 2 + usize::from(*items.get(i + 1)?);
            let args = items.get(i + 2..end)?;
            match (tag, args) {
                (0x8f, _) => {
                    let extent = e.table_row_header_fields(i)?[0];
                    if !(2..=2048).contains(&extent) {
                        return None;
                    }
                    self.grid = Some(extent);
                    let first = e.unit_start() + 6 + i;
                    self.grid_fields = Some(first..first + args.len());
                }
                (0x20, [mode @ (8 | 9), v, _, _]) if *v > 0 => {
                    if self.pitch.replace((*mode, *v)).is_some() {
                        return None;
                    }
                }
                (0x26, fields) => {
                    if let Some(indent) = native_indent_fields(fields) {
                        self.indent = indent;
                    }
                }
                (0x24, [v @ (0..=2)]) => self.align = *v,
                _ => {}
            }
            i = end;
        }
        Some(())
    }

    fn cell(&mut self, e: &DocumentTextFlowEvent) -> Option<()> {
        let [
            28,
            48,
            12,
            0,
            left,
            right,
            align @ (0..=3 | 255),
            flags,
            12,
            0,
            48,
            31,
        ] = e.raw_words()
        else {
            return None;
        };
        if left >= right || *right > self.grid? {
            return None;
        }
        if let Some(prev) = self.cells.last() {
            let (a, b) = (prev.left, prev.right);
            // A repeated full-width slot can carry a continuation in the
            // same paragraph. Never stack two distinct slots on top of it.
            if a == *left && b == *right && a == 0 && b == self.grid? {
                return Some(());
            }
            if *left < b {
                return None;
            }
        }
        self.cells.push(Cell {
            start: e.unit_end(),
            left: *left,
            right: *right,
            align: if matches!(flags, 0 | 2) { *align } else { 255 },
        });
        Some(())
    }

    fn finish(&mut self, rows: &mut Vec<Row>, end: usize, hard: bool) -> Option<()> {
        if end <= self.start {
            return None;
        }
        self.end = end;
        self.hard = hard;
        rows.push(std::mem::replace(
            self,
            Self {
                start: end,
                ..Self::default()
            },
        ));
        Some(())
    }
}

fn rows(flow: &DocumentTextFlow) -> Option<Vec<Row>> {
    let mut out = Vec::new();
    let mut row = Row::default();
    for e in flow.events() {
        match e.kind() {
            DocumentTextFlowKind::Record => match e.record_class()? {
                16 => {
                    if row.header {
                        row.finish(&mut out, e.unit_start(), false)?;
                    }
                    row.header(e)?;
                }
                32 if e.unit_start() == row.start => {
                    row.section = Some(section_style_number(e)?);
                }
                48 => row.cell(e)?,
                0 => {
                    if let Some(id) = e.frame_anchor_id() {
                        row.anchors.push((e.unit_start(), id));
                    }
                }
                _ => return None,
            },
            DocumentTextFlowKind::Control => match e.code()? {
                12 | 14 => row.finish(&mut out, e.unit_end(), e.code() == Some(12))?,
                0 | 28 => {}
                _ => return None,
            },
            DocumentTextFlowKind::Text if row.grid.is_none() => {
                let mut at = e.unit_start();
                for c in e.text().chars() {
                    at += c.len_utf16();
                    if c == '\n' {
                        row.finish(&mut out, at, false)?;
                    }
                }
                if at != e.unit_end() {
                    return None;
                }
            }
            _ => {}
        }
    }
    (row.start == flow.source_span().unit_end()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_report_rows_keep_cell_breaks_and_check_both_edges() {
        let parse = |start: u16, limit: u16| {
            let words = [
                28u16, 16, 20, 0, 2, 3, 0, 20, 0, 143, 3, 40, 0, 0, 65535, 0, 20, 0, 16, 31, 28,
                48, 12, 0, 0, 20, 255, 0, 12, 0, 48, 31, 65, 10, 28, 48, 12, 0, start, limit, 2, 0,
                12, 0, 48, 31, 66, 10, 14, 67, 12, 68, 10,
            ];
            let b = words
                .into_iter()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>();
            rows(&DocumentTextFlow::from_map(
                "text",
                &b,
                &map_document_text_content(&b),
            ))
        };
        let all = parse(20, 40).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(
            all[0]
                .cells
                .iter()
                .map(|c| (c.start, c.left, c.right, c.align))
                .collect::<Vec<_>>(),
            [(32, 0, 20, 255), (46, 20, 40, 2)]
        );
        assert_eq!((all[0].start, all[0].end), (0, 49));
        assert!(all[1].hard);
        assert!(!all[2].hard);
        for (a, b) in [(19, 40), (20, 41), (20, 20)] {
            assert!(parse(a, b).is_none());
        }
    }
}
