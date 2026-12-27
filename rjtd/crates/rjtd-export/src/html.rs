use rjtd_model::{Block, Document, DocumentFootnoteTextCandidate, Inline};

pub fn to_html(document: &Document) -> String {
    let mut output = String::new();
    output.push_str(
        "<!DOCTYPE html>\n<html lang=\"ja\">\n<head><meta charset=\"UTF-8\"></head>\n<body>\n",
    );

    let notes = document.footnote_text_candidates();
    let linked = match notes.as_slice() {
        [note] => note_location(document, note).map(|position| (position, note)),
        _ => None,
    };
    for (b, block) in document.blocks().iter().enumerate() {
        match block {
            Block::Paragraph(paragraph) => {
                output.push_str("<p>");
                for (i, inline) in paragraph.inlines().iter().enumerate() {
                    let marker = linked.is_some_and(|(position, _)| position == (b, i));
                    if marker {
                        output.push_str("<a role=\"doc-noteref\" href=\"#rjtd-note\">");
                    }
                    push_inline_html(&mut output, inline);
                    if marker {
                        output.push_str("</a>");
                    }
                }
                output.push_str("</p>\n");
            }
            Block::Unknown(_) => {}
        }
    }

    // An accessible source-linked note in reading order, without asserting
    // which printed page, separator, or note area the author selected.
    if let Some((_, note)) = linked {
        output.push_str(
            "<aside id=\"rjtd-note\" role=\"doc-footnote\" data-placement-decoded=\"false\">",
        );
        push_html_escaped(&mut output, note.marker());
        output.push(' ');
        push_html_escaped(&mut output, note.text());
        output.push_str("</aside>\n");
    }
    output.push_str("</body>\n</html>\n");
    output
}

fn note_location(
    document: &Document,
    note: &DocumentFootnoteTextCandidate,
) -> Option<(usize, usize)> {
    let marker = note.body_marker_span();
    let mut found = None;
    for (b, block) in document.blocks().iter().enumerate() {
        let Block::Paragraph(para) = block else {
            continue;
        };
        for (i, inline) in para.inlines().iter().enumerate() {
            let Inline::Text(run) = inline else { continue };
            // The model run omits the two framing words in the source span.
            if run.text() == note.marker()
                && run.source_span().is_some_and(|s| {
                    marker.unit_start().checked_add(1) == Some(s.unit_start())
                        && s.unit_end().checked_add(1) == Some(marker.unit_end())
                })
                && found.replace((b, i)).is_some()
            {
                return None;
            }
        }
    }
    found
}

fn push_inline_html(output: &mut String, inline: &Inline) {
    match inline {
        Inline::Text(text) => push_html_escaped(output, text.text()),
        Inline::Ruby(ruby) => {
            output.push_str(if ruby.below_base_candidate() {
                "<ruby style=\"ruby-position:under\" data-placement-decoded=\"false\">"
            } else {
                "<ruby>"
            });
            push_html_escaped(output, ruby.base_text());
            output.push_str("<rt>");
            push_html_escaped(output, ruby.annotation_text());
            output.push_str("</rt></ruby>");
        }
        Inline::Unknown(_) => {}
    }
}

fn push_html_escaped(output: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            _ => output.push(ch),
        }
    }
}
