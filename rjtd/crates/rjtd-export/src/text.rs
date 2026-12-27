use rjtd_model::{Block, Document, DocumentFootnoteTextCandidate, Inline};

pub fn to_plain_text(document: &Document) -> String {
    document.plain_text()
}

/// A cached source link must resolve to exactly one live marker. A
/// coincidental occurrence of the same text is not a reference.
pub(super) fn linked_note(
    document: &Document,
) -> Option<((usize, usize), DocumentFootnoteTextCandidate)> {
    let [note]: [_; 1] = document.footnote_text_candidates().try_into().ok()?;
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
    found.map(|position| (position, note))
}

/// Separators only. No header, geometry or merged-cell semantics are implied.
pub(super) struct TableBreaks {
    block: usize,
    columns: usize,
    cells: usize,
}

impl TableBreaks {
    pub(super) fn find(document: &Document) -> Option<Self> {
        let mut tables = document
            .table_candidates()
            .iter()
            .filter(|t| t.kind() == "documentTextControlRunTableCandidate");
        let table = tables.next()?;
        let rows = table.intervals();
        let columns = rows.first()?.column_segments().len();
        if tables.next().is_some()
            || table.delimiter_code() != 14
            || table.basis() != rjtd_model::TextCountRangeOverlapBasis::Unit
            || columns < 2
            || rows
                .iter()
                .any(|r| r.column_segments().len() != columns || r.line_break_count() != 0)
        {
            return None;
        }
        // Require an exact paragraph prefix, with at most one ordinary
        // trailing text run beyond the table. Keep original padding on output.
        let cells = rows.len().checked_mul(columns)?;
        let mut matched = None;
        for (block, item) in document.blocks().iter().enumerate() {
            let Block::Paragraph(p) = item else { continue };
            let Some((prefix, suffix)) = p.inlines().split_at_checked(cells) else {
                continue;
            };
            if !suffix.is_empty()
                && !matches!(suffix, [Inline::Text(t)] if t.source_span()
                .is_some_and(|s| s.unit_start() >= table.source_end()))
            {
                continue;
            }
            let exact = rows
                .iter()
                .flat_map(|r| r.column_segments())
                .zip(prefix)
                .all(|(cell, inline)| {
                    matches!(inline, Inline::Text(run) if !cell.text().is_empty()
                    && run.text().trim() == cell.text()
                    && run.source_span().is_some_and(|span| {
                        cell.source_start() == Some(span.unit_start())
                            && cell.source_end() == Some(span.unit_end())
                    }))
                });
            if exact && matched.replace(block).is_some() {
                return None;
            }
        }
        Some(Self {
            block: matched?,
            columns,
            cells,
        })
    }

    pub(super) fn before(
        &self,
        block: usize,
        inline: usize,
        row_break: &'static str,
    ) -> &'static str {
        if block != self.block || inline == 0 || inline > self.cells {
            ""
        } else if inline.is_multiple_of(self.columns) {
            row_break
        } else {
            " | "
        }
    }
}

pub fn to_markdown(document: &Document) -> String {
    let mut output = String::new();

    let breaks = TableBreaks::find(document);
    for (b, block) in document.blocks().iter().enumerate() {
        match block {
            Block::Paragraph(paragraph) => {
                // A Markdown delimiter can straddle two source style runs.
                let mut text = String::new();
                for (i, fragment) in paragraph.visible_text_fragments().enumerate() {
                    if let Some(table) = &breaks {
                        text.push_str(table.before(b, i, "\n\n"));
                    }
                    text.push_str(fragment);
                }
                push_literal_paragraph(&mut output, &text);
            }
            Block::Unknown(_) => {
                output.push_str("<!-- UnknownBlock preserved by rjtd -->\n\n");
            }
        }
    }

    if let Some((_, note)) = linked_note(document) {
        let text = format!("{} {}", note.marker(), note.text());
        push_literal_paragraph(&mut output, &text.replace("\r\n", "\n").replace('\r', "\n"));
    }
    output
}

fn push_literal_paragraph(output: &mut String, text: &str) {
    for line in text.split_inclusive('\n') {
        push_literal_line(output, line);
    }
    output.push_str("\n\n");
}

fn push_literal_line(output: &mut String, line: &str) {
    let content = line.trim_start_matches([' ', '\t']);
    let start = line.len() - content.len();
    let digits = content.bytes().take_while(u8::is_ascii_digit).count();
    let may_link = line.contains("](") || line.contains("][") || line.contains("]:");
    let may_email = line.contains('@') && line.contains('>');
    let mut chars = line.char_indices().peekable();
    let mut previous = None;
    while let Some((i, ch)) = chars.next() {
        if i == 0 && (start >= 4 || line[..start].contains('\t')) {
            // Prevent an indented code block from consuming the indent.
            output.push_str(if ch == '\t' { "&#9;" } else { "&#32;" });
            previous = Some(ch);
            continue;
        }
        let next = chars.peek().map(|&(_, c)| c);
        let space_after = next.is_none_or(char::is_whitespace);
        let escape = match ch {
            '\\' => next.is_none_or(|c| c.is_ascii_punctuation() || c == '\n'),
            '<' => next.is_some_and(|c| {
                c.is_ascii_alphabetic() || "/!?".contains(c) || (may_email && !c.is_whitespace())
            }),
            '&' => {
                let tail = &line[i + 1..];
                let n = tail
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
                    .count();
                n != 0 && tail.as_bytes().get(n) == Some(&b';')
            }
            '[' => may_link,
            '`' => true,
            '*' | '_' => {
                let space_before = previous.is_none_or(char::is_whitespace);
                let inside_word = ch == '_'
                    && previous.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric);
                !inside_word && (i == start || !space_before || !space_after)
            }
            '.' | ')' => (1..=9).contains(&digits) && i == start + digits && space_after,
            '>' => i == start,
            '#' => i == start && (space_after || next == Some('#')),
            '+' => i == start && space_after,
            '-' => i == start && (space_after || content.starts_with("---")),
            '~' => i == start && content.starts_with("~~~"),
            '=' => i == start && content.trim_end().bytes().all(|b| b == b'='),
            _ => false,
        };
        if escape {
            output.push('\\');
        }
        output.push(ch);
        previous = Some(ch);
    }
}
