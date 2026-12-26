//! Bounded stdin/file targets for external mutation runners; no renderer or fonts.
use std::io::{self, Cursor, Read, Write};

use rjtd_core::ParseLimits;
use rjtd_core::document_text::{
    DocumentTextRecord, map_document_text_with_row_headers, parse_document_text,
};
use rjtd_model::parse_document_with_limits;

const MAX_INPUT: usize = 128 * 1024;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if let [flag, path] = args.as_slice()
        && matches!(
            flag.as_str(),
            "--write-synthetic-seed" | "--write-regular-seed"
        )
    {
        let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new()))?;
        let regular_text;
        let text: &[u8] = if flag == "--write-regular-seed" {
            let mut text = vec![0; 32];
            text[..8].copy_from_slice(b"SsmgV.01");
            text[20..28].copy_from_slice(b"TextV.01");
            text[28..32].copy_from_slice(&3001_u32.to_be_bytes());
            text.extend([0, 0x1f]);
            text.extend("A".repeat(3000).encode_utf16().flat_map(u16::to_be_bytes));
            regular_text = text;
            &regular_text
        } else {
            include_bytes!("../tests/fixtures/interpretation/named-style-tail.bin")
        };
        cfb.create_stream("/DocumentText")?.write_all(text)?;
        cfb.create_stream("/Footnote")?
            .write_all(&[0xff, 0, 0x55])?;
        if flag == "--write-regular-seed" {
            // Storage creation timestamps would make the generated seed vary.
            cfb.create_stream("/UnknownRegular")?
                .write_all(&[0xa5; 5000])?;
        }
        // Refuse to overwrite an existing file, including a user-owned seed.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(&cfb.into_inner().into_inner())?;
        return Ok(());
    }
    let Some(target) = args.first() else {
        return Err("usage: fuzz_interpretation <document|document-text> [file|-]".into());
    };
    if !matches!(target.as_str(), "document" | "document-text") || args.len() > 2 {
        return Err("expected document or document-text and an optional input file".into());
    }
    let reader: Box<dyn Read> = match args.get(1).map(String::as_str) {
        None | Some("-") => Box::new(io::stdin()),
        Some(path) => Box::new(std::fs::File::open(path)?),
    };
    let mut input = Vec::new();
    reader.take(MAX_INPUT as u64 + 1).read_to_end(&mut input)?;
    if input.len() > MAX_INPUT {
        println!("rejected-input-limit");
        return Ok(());
    }
    if target == "document-text" {
        let parsed = parse_document_text(&input);
        let (map, rows) = map_document_text_with_row_headers(&input);
        let mut next = map.content_span().map_or(0, |span| span.unit_start());
        let limit = map
            .content_span()
            .map_or(input.len() / 2, |span| span.unit_end());
        for &record in map.records() {
            let span = record.source_span();
            let start = span.unit_start();
            assert!(next <= start && start < span.unit_end() && span.unit_end() <= limit);
            assert_eq!(DocumentTextRecord::at(&input, start), Some(record));
            next = span.unit_end();
            let first = map
                .entries()
                .partition_point(|entry| entry.unit_end() <= start);
            for entry in map.entries()[first..]
                .iter()
                .take_while(|entry| entry.unit_start() < next)
            {
                // Only the mapped opening control may overlap a complete frame.
                assert_eq!(
                    (entry.unit_start(), entry.unit_end(), entry.code()),
                    (start, start + 1, Some(0x001c))
                );
            }
        }
        for row in rows {
            let span = row.source_span();
            assert_eq!(
                span.unit_end() - span.unit_start(),
                usize::from(row.total_len_words())
            );
            for pair in row.pairs() {
                assert!(span.byte_start() <= pair.source_span().byte_start());
                assert!(pair.source_span().byte_end() <= span.byte_end());
            }
        }
        let mut end = 0;
        for entry in map.entries() {
            assert!(entry.byte_start() >= end);
            assert!(entry.byte_start() <= entry.byte_end());
            assert!(entry.byte_end() <= input.len());
            assert_eq!(entry.unit_start() * 2, entry.byte_start());
            assert_eq!(entry.unit_end() * 2, entry.byte_end());
            end = entry.byte_end();
        }
        assert_eq!(
            parsed.plain_text(),
            map.entries()
                .iter()
                .filter(|entry| matches!(
                    entry.kind(),
                    rjtd_core::document_text::DocumentTextMapKind::TextRun
                        | rjtd_core::document_text::DocumentTextMapKind::InlineText
                ))
                .map(|entry| entry.text())
                .collect::<String>()
        );
        println!("accepted");
    } else {
        let limits = ParseLimits::DEFAULT
            .with_max_input_bytes(MAX_INPUT)
            .with_max_decompressed_bytes(MAX_INPUT * 2)
            .with_max_total_decompressed_bytes(MAX_INPUT * 2)
            .with_max_streams(64)
            .with_max_stream_bytes(MAX_INPUT * 2)
            .with_max_records(4096)
            .with_max_record_bytes(MAX_INPUT * 2)
            .with_max_images(8)
            .with_max_image_bytes(MAX_INPUT)
            .with_max_image_width(512)
            .with_max_image_height(512)
            .with_max_image_pixels(512 * 512);
        println!(
            "{}",
            if let Ok(document) = parse_document_with_limits(&input, limits) {
                assert_eq!(document.source_containers()[0].bytes(), input);
                for source in document.source_containers() {
                    // Bound per-read payload allocation even for malformed declarations.
                    for entry in source.directory_entries()? {
                        if entry.kind() == rjtd_core::container::CfbDirectoryEntryKind::Stream
                            && let Ok(snapshot) =
                                source.read_stream_with_limit(entry.id(), MAX_INPUT * 2)
                        {
                            assert_eq!(snapshot.directory_entry().id(), entry.id());
                            assert!(snapshot.bytes().len() as u64 <= entry.size());
                            assert!(snapshot.bytes().len() <= MAX_INPUT * 2);
                            if snapshot.is_complete() {
                                assert_eq!(snapshot.bytes().len() as u64, entry.size());
                            }
                        }
                    }
                }
                if let Some(flow) = document.document_text_flow() {
                    let mut cursor = flow.source_span().unit_start();
                    for event in flow.events() {
                        assert_eq!(event.unit_start(), cursor);
                        assert!(event.unit_end() > cursor);
                        if event.kind() == rjtd_model::DocumentTextFlowKind::Record {
                            assert_eq!(event.raw_words().len(), event.unit_end() - cursor);
                        }
                        cursor = event.unit_end();
                    }
                    assert_eq!(cursor, flow.source_span().unit_end());
                }
                if let Some(event) = document.document_text_flow().and_then(|flow| {
                    flow.events().iter().find(|event| {
                        event.kind() == rjtd_model::DocumentTextFlowKind::Text
                            && event
                                .text()
                                .starts_with(|c: char| c.is_ascii_alphanumeric())
                    })
                }) {
                    let unit = event.unit_start();
                    let span =
                        rjtd_model::TextSourceSpan::new(unit * 2, (unit + 1) * 2, unit, unit + 1);
                    let expected = &event.text()[..1];
                    if let Ok(patch) =
                        document.prepare_original_ascii_replacement(&span, expected, "Q", MAX_INPUT)
                    {
                        assert_eq!(patch.bytes().len(), input.len());
                        assert_eq!(document.source_containers()[0].bytes(), input);
                        for (index, (before, after)) in input.iter().zip(patch.bytes()).enumerate()
                        {
                            if !patch
                                .patched_ranges()
                                .iter()
                                .any(|range| range.contains(&index))
                            {
                                assert_eq!(before, after);
                            }
                        }
                        assert!(parse_document_with_limits(patch.bytes(), limits).is_ok());
                    }
                }
                "accepted"
            } else {
                "rejected"
            }
        );
    }
    Ok(())
}
