use super::support::{cfb_with_streams, extend_units};
use crate::*;

fn sheet(
    columns: usize,
    edit: impl FnOnce(&mut Vec<u16>, &mut Vec<u16>, &mut Vec<u16>),
) -> Document {
    let multi = columns == 4;
    let mut view = vec![0; 10];
    let mut record = |code: u16, payload: &[u8]| {
        extend_units(&mut view, &[code, payload.len() as u16]);
        view.extend(payload);
    };
    let mut size = vec![0; 266 + usize::from(multi)];
    let width = if multi { 35200_u32 } else { 10000 };
    size[2..6].copy_from_slice(&(width << 8).to_be_bytes());
    size[6..10].copy_from_slice(&(14000_u32 << 8).to_be_bytes());
    record(0x1001, &size);
    let mut margins = vec![];
    extend_units(&mut margins, &[0xf8, 1000, 1000, 1000, 1000, 400]);
    margins.resize(34 + usize::from(multi), 0);
    record(0x1002, &margins);
    let mut font = vec![0; 20];
    font[0] = 0x1f;
    font[3..5].copy_from_slice(&320_u16.to_be_bytes());
    record(0x1006, &font);
    record(0x100b, &[2, 0, 13, 0, 4, 0, 0, 0, 8]);

    let mut words = Vec::new();
    let mut lines = vec![if multi { 0x909 } else { 0x908 }, 0, 1, 0, 0, 0, 0, 0, 0];
    let rows = if multi { 8 } else { 2 };
    for row in 0..rows {
        let start = words.len();
        words.extend([
            28, 16, 19, 0, 143, 7, 100, 0, 0, 8, 97, 0, 0, 65535, 0, 19, 0, 16, 31,
        ]);
        for x in [0, 50] {
            words.extend([28, 48, 12, 0, x, x + 48, 255, 0, 12, 0, 48, 31]);
            words.extend([65 + row, if x == 0 { 49 } else { 50 }, 10]);
        }
        words.push(14);
        lines.extend([
            (words.len() - start) as u16,
            if row == 0 && multi {
                11
            } else if row % 2 == 0 {
                3
            } else {
                2
            },
        ]);
    }
    lines.extend([1, if multi { 2 } else { 3 }, 0xff00, 2]);
    lines[4] = rows + 2;
    lines[6] = if multi { 4 } else { rows };
    lines[8] = rows + 1;
    let mut page = vec![0_u16; 48];
    page[3] = 16;
    page[8] = 1;
    page[13] = lines[6] - 1;
    page[20] = 20;
    page[25] = 320;
    page[27] = 340;
    if multi {
        page.extend([0, 0, 3, 1, 0, 4, 0, 8]);
    }
    edit(&mut words, &mut lines, &mut page);
    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    text[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    extend_units(&mut text, &words);
    let bytes = |w: &[u16]| w.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>();
    parse_document(&cfb_with_streams(&[
        ("/DocumentText", &text),
        ("/LineMark", &bytes(&lines)),
        ("/PageMark", &bytes(&page)),
        (
            "/PaperMark",
            &bytes(&[0, 3, 0, 12, 0, 2, 0, 0, if multi { 2 } else { 1 }, 16]),
        ),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ]))
    .unwrap()
}

#[test]
fn ruled_cells_share_rows_and_keep_source_positions() {
    for columns in [1, 4] {
        let doc = sheet(columns, |_, _, _| {});
        let core = DocumentCore::from_document(doc.clone());
        assert_eq!(core.page_count(), 1);
        assert_eq!(core.page_layout().landscape(), columns == 4);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), 4 * columns);
        assert!(lines.iter().all(|l| l.ruled_slot.is_some()));
        let a = core.cursor_rect_for(0, 0).unwrap();
        let b = core.cursor_rect_for(1, 0).unwrap();
        let c = core.cursor_rect_for(2, 0).unwrap();
        assert_eq!(a.y, b.y);
        assert!(a.x < b.x && c.y > a.y);
        assert!(
            core.hit_test(0, b.x + 0.1, b.y + 1.0)
                .unwrap()
                .contains(r#""paragraphIndex":1,"#)
        );
        let svg = core.render_page_svg(0).unwrap();
        assert_eq!(svg.matches(">A1</text>").count(), 1);
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(
            layer.matches("legacy-ruled-sheet-candidate").count(),
            lines.len()
        );
        assert!(matches!(
            DocumentCore::from_document_with_limits(
                doc,
                ParseLimits::DEFAULT.with_max_page_lines(lines.len() - 1)
            ),
            Err(Error::ResourceLimit {
                resource: "document page lines",
                ..
            })
        ));
    }
}

#[test]
fn ruled_sheets_require_consistent_ranges_cells_and_paper() {
    for doc in [
        sheet(1, |words, _, _| words[5] = 8),
        sheet(1, |words, _, _| words[23] = 55),
        sheet(1, |words, _, _| words[6] = 200),
        sheet(1, |words, _, _| words[49] = 12),
        sheet(1, |_, lines, _| lines[9] -= 1),
        sheet(1, |_, _, page| page[13] = 0),
        sheet(1, |_, _, page| page[27] = 0),
        sheet(4, |_, lines, _| lines[14] = 2),
        sheet(4, |_, _, page| page[49] = 1),
        sheet(4, |_, _, page| *page.last_mut().unwrap() += 3),
    ] {
        assert!(ruled_page(&doc, WritingMode::Horizontal).is_none());
    }
    assert!(ruled_page(&sheet(1, |_, _, _| {}), WritingMode::VerticalRl).is_none());
}

#[test]
fn logical_break_requires_paired_ranges_on_one_sheet() {
    for (page_index, control, flag, accepted) in [
        (0, 12, 0x82, true),
        (1, 12, 0x82, false),
        (0, 11, 0x82, false),
        (0, 12, 2, false),
    ] {
        let doc = sheet(4, |words, lines, page| {
            // End the section, break, then reopen it on the same paper.
            let at: usize = lines[9..17].iter().step_by(2).map(|v| *v as usize).sum();
            words.splice(
                at..at,
                [
                    28, 32, 12, 0, 1, 0, 0, 0, 12, 0, 32, 31, 10, control, 28, 32, 12, 0, 0, 1, 0,
                    0, 12, 0, 32, 31, 10,
                ],
            );
            lines.splice(17..17, [13, 11, 1, flag, 13, 11]);
            lines[24] = 2;
            lines[4] += 3;
            lines[6] += 2;
            lines[8] += 3;
            page[13] += 2;
            page[49] = page_index;
            page[51] = 0;
            page[53] += 2;
            page[55] += 3;
        });
        assert_eq!(
            ruled_page(&doc, WritingMode::Horizontal).is_some(),
            accepted
        );
    }
}
