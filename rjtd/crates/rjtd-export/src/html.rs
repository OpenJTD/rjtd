use super::text::{TableBreaks, linked_note};
use rjtd_model::{Block, Document, Inline};

pub fn to_html(document: &Document) -> String {
    let mut output = String::new();
    output.push_str(
        "<!DOCTYPE html>\n<html lang=\"ja\">\n<head><meta charset=\"UTF-8\"></head>\n<body>\n",
    );

    let linked = linked_note(document);
    let breaks = TableBreaks::find(document);
    for (b, block) in document.blocks().iter().enumerate() {
        match block {
            Block::Paragraph(paragraph) => {
                output.push_str("<p>");
                for (i, inline) in paragraph.inlines().iter().enumerate() {
                    if let Some(table) = &breaks {
                        output.push_str(table.before(b, i, "</p>\n<p>"));
                    }
                    let marker = linked
                        .as_ref()
                        .is_some_and(|(position, _)| *position == (b, i));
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
