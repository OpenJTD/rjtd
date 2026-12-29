use super::*;

#[test]
fn vertical_manuscript_recovery_requires_one_break_and_two_exact_resets() {
    let mut data = vec![0; BASE_UNIT * 2];
    let marker = [28u16, 16, 10, 0, 65535, 0, 10, 0, 16, 31];
    let text = [65, 66, 67, 10]
        .into_iter()
        .chain(marker)
        .chain([68, 69, 10])
        .chain(marker);
    data.extend(text.flat_map(u16::to_be_bytes));
    let end = data.len() / 2;
    let mut line = vec![0; HEADER_BYTES];
    line[9] = 3;
    // Body offsets 0..2, reset at 2, 2..4, 4..16, 16..17,
    // and the empty 10-unit header plus its one terminal unit.
    for (d, f) in [(2_i16, 3_u16), (-3, 1), (17, 2), (1, 0), (11, 2), (-29, 2)] {
        line.extend(d.to_be_bytes());
        line.extend(f.to_be_bytes());
    }
    let check = |l: &[u8], t: &[u8]| {
        let mut rows: Vec<_> = LineMarkDeltas::new(l).intervals().collect();
        recover_last_panel(l, t, end, &mut rows, 5)?;
        Some(
            rows.into_iter()
                .map(|r| (r.unit_end - BASE_UNIT, r.flag_word))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        check(&line, &data),
        Some(vec![(2, 3), (4, 1), (16, 2), (17, 0), (28, 2)])
    );
    for n in 0..line.len() {
        assert!(check(&line[..n], &data).is_none());
    }
    for n in [9, 23, 25, 27, 33, 37, 39, 41] {
        line[n] ^= 1;
        assert!(check(&line, &data).is_none(), "byte {n}");
        line[n] ^= 1;
    }
    for unit in [2, 3, 4, 5, 6, 8, 10, 13, 14, 15] {
        let mut changed = data.clone();
        changed[(BASE_UNIT + unit) * 2 + 1] = 0;
        assert!(check(&line, &changed).is_none(), "unit {unit}");
    }
}
use crate::{DocumentTextEdit, parse_document, tests::support::cfb_with_streams};

fn manuscript(change: impl FnOnce(&mut Vec<u8>, &mut [u8], &mut [u8])) -> Vec<u8> {
    let be = |w: &[u16]| w.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<_>>();
    let mut styles = vec![0; 10];
    let mut record = |id, payload: &[u8]| {
        styles.extend(be(&[id, payload.len() as u16]));
        styles.extend(payload);
    };
    let mut view = vec![0; 269];
    view[..4].copy_from_slice(&[15, 0, 11, 0]);
    view[4..8].copy_from_slice(&(12000_u32 << 8).to_be_bytes());
    view[8..12].copy_from_slice(&(9000_u32 << 8).to_be_bytes());
    record(0x1001, &view);
    let mut margins = be(&[248, 1000, 1000, 1000, 1000, 400]);
    margins.extend([0x52, 1, 1]);
    margins.resize(36, 0);
    record(0x1002, &margins);
    let mut font = [0; 20];
    font[0] = 31;
    font[3..5].copy_from_slice(&500_u16.to_be_bytes());
    record(0x1006, &font);
    record(0x100b, &[0xc2, 0, 0, 1, 0, 4, 0x40, 0, 4, 0, 0, 0, 8]);
    record(0x100d, &[2, 0, 4]);

    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    let words: Vec<_> = "ABCDEFGHIJKLMNOPQ\n"
        .encode_utf16()
        .chain(PARAGRAPH)
        .chain("RST\n".encode_utf16())
        .chain(PARAGRAPH)
        .collect();
    text[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    text.extend(be(&words));
    // Eight full columns, two interrupted by a reset, two recovered
    // beyond the declared count, then the terminal reset.
    let mut line = be(&[0x909, 0, 1, 0, 10, 0, 4, 0, 7]);
    for i in 0..8 {
        line.extend(be(&[2, u16::from(i % 4 == 0)]));
    }
    line.extend(be(&[
        (-17_i16) as u16,
        1,
        31,
        2,
        2,
        0,
        11,
        2,
        (-44_i16) as u16,
        2,
    ]));
    let mut page = be(&[0, 4, 0, 16, 0, 2]);
    for (i, (first, last)) in [(0, 3), (4, 7), (8, 9), (10, 10)].into_iter().enumerate() {
        let mut entry = [0; 42];
        entry[1] = i as u16 / 2;
        entry[2] = if i % 2 == 0 { 1 } else { 3 };
        entry[5] = first;
        entry[7] = last;
        entry[14] = 700;
        entry[19] = 500;
        entry[21] = 1200;
        if i < 2 {
            entry[26] = 3600;
        }
        page.extend(be(&entry));
    }
    let mut paper = be(&[0, 2, 0, 12, 0, 1, 0, 0, 2, 16, 0, 2, 2, 0, 0, 4, 2, 0]);
    change(&mut line, &mut page, &mut paper);
    cfb_with_streams(&[
        ("/DocumentText", &text),
        ("/LineMark", &line),
        ("/PageMark", &page),
        ("/PaperMark", &paper),
        ("/DocumentViewStyles", &styles),
    ])
}

fn edit(bytes: &[u8], at: usize, expected: &str, replacement: &str) -> Result<Vec<u8>> {
    parse_document(bytes)?.prepare_original_text_edits(
        &[DocumentTextEdit {
            unit_start: BASE_UNIT + at,
            expected,
            replacement,
        }],
        1024 * 1024,
    )
}

#[test]
fn manuscript_save_rebases_verified_terminal_and_round_trips() {
    let original = manuscript(|_, _, _| {});
    let before = parse_document(&original).unwrap();
    let stream = |b: &Document| raw_stream_bytes(b, "/LineMark").unwrap().to_vec();
    let old = stream(&before);
    for (value, extra) in [("Z", 0), ("😀", 1), ("xyz", 2)] {
        let changed = edit(&original, 0, "A", value).unwrap();
        let doc = parse_document(&changed).unwrap();
        let mut expected = old.clone();
        for (i, delta) in [
            (0, 2_i16 + extra),
            (8, -17 - extra),
            (9, 31 + extra),
            (12, -44 - extra),
        ] {
            let start = HEADER_BYTES + i * RECORD_BYTES;
            expected[start..start + 2].copy_from_slice(&delta.to_be_bytes());
        }
        assert_eq!(stream(&doc), expected);
        for name in ["/PageMark", "/PaperMark", "/DocumentViewStyles"] {
            assert_eq!(
                raw_stream_bytes(&before, name),
                raw_stream_bytes(&doc, name)
            );
        }
        let back = parse_document(&edit(&changed, 0, value, "A").unwrap()).unwrap();
        assert_eq!(stream(&back), old);
        assert_eq!(
            raw_stream_bytes(&back, "/DocumentText"),
            raw_stream_bytes(&before, "/DocumentText")
        );
    }
}

#[test]
fn manuscript_save_refuses_reflow_and_does_not_repair_unknown_capacity() {
    let original = manuscript(|_, _, _| {});
    for (at, old, new) in [(0, "A", "abcdef"), (16, "Q", "qq"), (30, "T", "tt")] {
        assert!(matches!(
            edit(&original, at, old, new),
            Err(Error::Unsupported(
                "edit changes unverified manuscript columns"
            ))
        ));
    }
    for variant in 0..6 {
        let damaged = manuscript(|line, page, paper| match variant {
            0 => line.push(0),
            1 => line[HEADER_BYTES + 12 * RECORD_BYTES + 1] ^= 1,
            2 => line[HEADER_BYTES + 11 * RECORD_BYTES + 3] ^= 1,
            3 => page[96 + 7] ^= 1,
            4 => paper[23] ^= 1,
            _ => paper[27] ^= 1,
        });
        let before = parse_document(&damaged).unwrap();
        let changed = parse_document(&edit(&damaged, 0, "A", "ab").unwrap()).unwrap();
        let tail = HEADER_BYTES + 10 * RECORD_BYTES;
        assert_eq!(
            &raw_stream_bytes(&before, "/LineMark").unwrap()[tail..],
            &raw_stream_bytes(&changed, "/LineMark").unwrap()[tail..]
        );
    }
}
