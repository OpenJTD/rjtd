//! Finish the classic, single-section PDF written by pdf-writer. This is not
//! a reader for arbitrary PDFs. Resolve objects by xref, never by looking for
//! object headers or resource names inside font, image or content bytes.
mod lzw;

use super::safety::{find_last_subslice, find_subslice};
use pdf_writer::Ref;
use std::collections::HashMap;

pub(super) struct PagePlacement {
    pub page: Ref,
    pub root: Ref,
    pub width: f32,
    pub height: f32,
}

const PT_PER_PX: f32 = 72.0 / 96.0;

impl PagePlacement {
    pub fn media_box(&self) -> pdf_writer::Rect {
        pdf_writer::Rect::new(0., 0., self.width * PT_PER_PX, self.height * PT_PER_PX)
    }

    fn matrix(&self) -> [f32; 6] {
        [self.width.recip(), 0., 0., self.height.recip(), 0., 0.]
    }

    fn content(&self, stream: &[u8]) -> Vec<u8> {
        let width = self.width * PT_PER_PX;
        let height = self.height * PT_PER_PX;
        let mut content = pdf_writer::Content::new();
        content.save_state();
        content.set_fill_rgb(1., 1., 1.);
        content.rect(0., 0., width, height);
        content.fill_nonzero();
        content.restore_state();
        // Keep the original multiplication order. The Form's implicit
        // bounding-box clip becomes an explicit clip in SVG coordinates.
        content.save_state();
        content.transform([width, 0., 0., height, 0., 0.]);
        content.transform(self.matrix());
        content.rect(0., 0., self.width, self.height);
        content.clip_nonzero();
        content.end_path();
        let mut bytes = content.finish();
        bytes.push(b'\n');
        write_page_operators(&mut bytes, stream);
        bytes.extend_from_slice(b"\nQ");
        bytes
    }
}

/// Put each upright filled glyph's local origin in the graphics matrix.
/// Use point units for its graphics state and compensate in the text
/// matrix. This keeps the old text spacing and baseline deltas visible to
/// readers that infer whitespace from the CTM. Moving x/y unchanged avoids
/// rounding twice. Leave rotated and stroked text in its original space.
fn write_page_operators(out: &mut Vec<u8>, stream: &[u8]) {
    let mut fill = true;
    let mut states = Vec::new();
    let mut lines = stream.split_inclusive(|&b| b == b'\n');
    while let Some(line) = lines.next() {
        match line {
            b"q\n" => states.push(fill),
            b"Q\n" => {
                if let Some(previous) = states.pop() {
                    fill = previous;
                }
            }
            mode if mode.ends_with(b" Tr\n") => fill = mode == b"0 Tr\n",
            _ => {}
        }
        out.extend_from_slice(line);
        if !fill || line != b"q\n" {
            continue;
        }
        let mut lookahead = lines.clone();
        if lookahead.next() != Some(b"BT\n") {
            continue;
        }
        let Some(xy) = lookahead
            .next()
            .and_then(|s| s.strip_prefix(b"1 0 0 -1 "))
            .and_then(|s| s.strip_suffix(b" Tm\n"))
        else {
            continue;
        };
        // Only normalize a complete, isolated text object. Keep unknown
        // operator sequences and their graphics state byte-for-byte.
        let mut tail = lookahead.clone();
        if numbers::<2>(xy).is_none()
            || !tail.next().is_some_and(|s| s.ends_with(b" Tf\n"))
            || !tail.next().is_some_and(|s| s.ends_with(b" Tj\n"))
            || tail.next() != Some(b"ET\n")
            || tail.next() != Some(b"Q\n")
        {
            continue;
        }
        // The upper f64 neighbor of 4/3 still multiplies by 0.75 to 1.
        // It avoids a slight accumulated shrink in PDFKit rasterization.
        out.extend_from_slice(b"1.3333333333333335 0 0 1.3333333333333335 ");
        out.extend_from_slice(xy);
        out.extend_from_slice(b" cm\nBT\n0.75 0 0 -0.75 0 0 Tm\n");
        lines = lookahead;
    }
}

/// The SVG converter includes the page's resources inside a normalized
/// Form. Move its direct dictionary verbatim (including nested references)
/// and reuse the original stream ID for the page contents.
pub(super) fn promote_page_streams(
    bytes: &[u8],
    pages: &[PagePlacement],
) -> Result<Vec<u8>, String> {
    let start = find_last_subslice(bytes, b"startxref\n").ok_or("missing PDF startxref")?;
    let table = number(
        bytes[start + 10..]
            .strip_suffix(b"\n%%EOF")
            .ok_or("invalid PDF trailer")?,
    )?;
    let mut xref = bytes
        .get(table..start)
        .ok_or("bad PDF xref offset")?
        .to_vec();
    let header = xref
        .strip_prefix(b"xref\n0 ")
        .ok_or("unexpected PDF xref format")?;
    let end = header
        .iter()
        .position(|&c| c == b'\n')
        .ok_or("missing PDF xref count")?;
    let count = number(&header[..end])?;
    let first = xref.len() - header.len() + end + 1;
    if count > (xref.len() - first) / 20 {
        return Err("truncated PDF xref".into());
    }
    let mut objects = Vec::new();
    for id in 1..count {
        let row = first + id * 20;
        if xref[row + 17] == b'f' {
            continue;
        }
        let offset = number(&xref[row..row + 10])?;
        let marker = format!("{id} 0 obj\n");
        if !bytes
            .get(offset..table)
            .is_some_and(|b| b.starts_with(marker.as_bytes()))
        {
            return Err(format!("invalid PDF xref for object {id}"));
        }
        objects.push((offset, id, row));
    }
    objects.sort_unstable();
    objects.push((table, 0, 0));
    enum Edit<'a> {
        Page(&'a [u8]),
        Contents(&'a PagePlacement, &'a [u8]),
        Pattern,
    }
    let mut edits = HashMap::new();
    for page in pages {
        let object = |id: Ref| -> Result<&[u8], String> {
            let row = first + id.get() as usize * 20;
            let offset = number(xref.get(row..row + 10).ok_or("missing PDF object")?)?;
            let index = objects
                .binary_search(&(offset, id.get() as usize, row))
                .map_err(|_| "missing PDF page or root")?;
            Ok(&bytes[offset..objects[index + 1].0])
        };
        let (resources, body) = split_root(object(page.root)?, page)?;
        for id in root_patterns(resources)? {
            if edits
                .insert(id, Edit::Pattern)
                .is_some_and(|v| !matches!(v, Edit::Pattern))
            {
                return Err("pattern conflicts with a page object".into());
            }
        }
        edits.insert(page.page.get() as usize, Edit::Page(resources));
        edits.insert(page.root.get() as usize, Edit::Contents(page, body));
    }

    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..objects[0].0]);
    for pair in objects.windows(2) {
        let (offset, id, row) = pair[0];
        let object = &bytes[offset..pair[1].0];
        let new_offset = format!("{:010}", out.len());
        if new_offset.len() != 10 {
            return Err("PDF offset exceeds classic xref capacity".into());
        }
        xref[row..row + 10].copy_from_slice(new_offset.as_bytes());
        match edits.remove(&id) {
            Some(Edit::Page(resources)) => {
                let end =
                    find_last_subslice(object, b">>\nendobj").ok_or("missing page dictionary")?;
                out.extend_from_slice(&object[..end]);
                out.extend_from_slice(resources);
                out.push(b'\n');
                out.extend_from_slice(&object[end..]);
            }
            Some(Edit::Contents(page, body)) => {
                let content = page.content(body);
                // Avoid a dictionary allocation for small drawings.
                let encoded = (content.len() >= 4096).then(|| lzw::encode(&content));
                const FILTER: &str = "  /Filter /LZWDecode\n";
                let (filter, bytes) = match encoded.as_deref() {
                    Some(data) if data.len() + FILTER.len() < content.len() => (FILTER, data),
                    _ => ("", content.as_slice()),
                };
                out.extend_from_slice(
                    format!(
                        "{id} 0 obj\n<<\n  /Length {}\n{filter}>>\nstream\n",
                        bytes.len()
                    )
                    .as_bytes(),
                );
                out.extend_from_slice(bytes);
                out.extend_from_slice(b"\nendstream\nendobj\n\n");
            }
            Some(Edit::Pattern) => write_page_pattern(&mut out, object)?,
            None => write_with_form_type(&mut out, object),
        }
    }
    if !edits.is_empty() {
        return Err("missing PDF page, content or pattern object".into());
    }
    let new_table = out.len();
    out.extend_from_slice(&xref);
    out.extend_from_slice(format!("startxref\n{new_table}\n%%EOF").as_bytes());
    Ok(out)
}

// Only the root resources change coordinate systems. Patterns in nested
// Forms and tiling cells keep their own local space. As with split_root,
// inspect just the dictionary generated by our SVG converter.
fn root_patterns(resources: &[u8]) -> Result<Vec<usize>, String> {
    let dict = std::str::from_utf8(resources).map_err(|_| "invalid root resources")?;
    let Some((_, tail)) = dict.split_once("\n    /Pattern ") else {
        return Ok(Vec::new());
    };
    let mut rows = tail.lines();
    if rows.next() != Some("<<") {
        return Err("unexpected root pattern dictionary".into());
    }
    let mut ids = Vec::new();
    for row in rows {
        if row == "    >>" {
            return Ok(ids);
        }
        let (name, id) = row
            .strip_prefix("      /")
            .and_then(|s| s.strip_suffix(" 0 R"))
            .and_then(|s| s.split_once(' '))
            .ok_or("invalid root pattern reference")?;
        if name.is_empty() {
            return Err("missing root pattern name".into());
        }
        ids.push(number(id.as_bytes())?);
    }
    Err("unterminated root pattern dictionary".into())
}

// A PDF pattern matrix targets the enclosing stream's default user space.
// Moving the drawing out of the normalized Form removes its pixel-to-point
// scale for patterns, even though the page's cm operators still scale paths.
fn write_page_pattern(out: &mut Vec<u8>, object: &[u8]) -> Result<(), String> {
    let end = find_subslice(object, b"\nstream\n").unwrap_or(object.len());
    let dict = &object[..end];
    // Existing tiling cells have their own preview density. Limit this
    // adjustment to axial and radial shading patterns (PatternType 2).
    if find_subslice(dict, b"\n  /Type /Pattern\n  /PatternType 1\n").is_some() {
        out.extend_from_slice(object);
        return Ok(());
    }
    if end != object.len()
        || find_subslice(dict, b"\n  /Type /Pattern\n  /PatternType 2\n").is_none()
    {
        return Err("unexpected root pattern type".into());
    }
    const KEY: &[u8] = b"\n  /Matrix [";
    let start = find_subslice(dict, KEY).ok_or("missing root pattern matrix")? + KEY.len();
    let stop =
        start + find_subslice(&dict[start..], b"]\n").ok_or("unterminated root pattern matrix")?;
    let matrix = numbers::<6>(&dict[start..stop]).ok_or("invalid root pattern matrix")?;
    let [a, b, c, d, e, f] = matrix.map(|x| x * PT_PER_PX);
    out.extend_from_slice(&object[..start]);
    out.extend_from_slice(format!("{a} {b} {c} {d} {e} {f}").as_bytes());
    out.extend_from_slice(&object[stop..]);
    Ok(())
}

fn number(value: &[u8]) -> Result<usize, String> {
    std::str::from_utf8(value)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "invalid PDF integer".into())
}

fn numbers<const N: usize>(input: &[u8]) -> Option<[f32; N]> {
    let mut fields = std::str::from_utf8(input).ok()?.split_ascii_whitespace();
    let mut values = [0.; N];
    for value in &mut values {
        *value = fields
            .next()?
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())?;
    }
    fields.next().is_none().then_some(values)
}

fn array<const N: usize>(line: &str, name: &str, expected: [f32; N]) -> bool {
    line.strip_prefix(name)
        .and_then(|v| v.strip_suffix(']'))
        .and_then(|v| numbers(v.as_bytes()))
        == Some(expected)
}

// Accept only the converter's root schema. Reject any extra rendering
// semantics (notably a transparency group) instead of discarding them.
fn split_root<'a>(object: &'a [u8], page: &PagePlacement) -> Result<(&'a [u8], &'a [u8]), String> {
    let stream = find_subslice(object, b"\nstream\n").ok_or("missing SVG root stream")?;
    let dict = std::str::from_utf8(&object[..stream]).map_err(|_| "invalid SVG root dictionary")?;
    let (header, resources) = dict
        .split_once("  /Resources ")
        .ok_or("missing SVG resources")?;
    let resources = resources
        .strip_suffix("\n>>")
        .filter(|s| s.starts_with("<<\n") && s.ends_with("\n  >>") && !s.contains("\n  /"))
        .ok_or("unexpected SVG resources")?;
    let mut lines = header.lines();
    let id = lines.next().ok_or("missing SVG object ID")?;
    if lines.next() != Some("<<") {
        return Err("invalid SVG root dictionary".into());
    }
    let length = lines
        .next()
        .and_then(|s| s.strip_prefix("  /Length "))
        .ok_or("missing SVG stream length")?;
    let len = number(length.as_bytes())?;
    if lines.next() != Some("  /Type /XObject")
        || lines.next() != Some("  /Subtype /Form")
        || !lines
            .next()
            .is_some_and(|line| array(line, "  /BBox [", [0., 0., page.width, page.height]))
        || !lines
            .next()
            .is_some_and(|line| array(line, "  /Matrix [", page.matrix()))
        || lines.next().is_some()
    {
        return Err(format!("unsupported SVG root placement in {id}"));
    }
    let payload = &object[stream + 8..];
    if !payload
        .get(len..)
        .is_some_and(|tail| tail.starts_with(b"\nendstream\nendobj"))
    {
        return Err("invalid SVG stream length".into());
    }
    let start = header.len();
    Ok((
        &object[start..start + "  /Resources ".len() + resources.len()],
        &payload[..len],
    ))
}

// Nested Forms still require an explicit FormType for Preview. Inspect
// only the dictionary before the stream, never the encoded data.
fn write_with_form_type(out: &mut Vec<u8>, object: &[u8]) {
    if let Some(stream) = find_subslice(object, b"\nstream\n") {
        let dict = &object[..stream];
        let subtype = b"\n  /Subtype /Form\n";
        if let Some(at) = find_subslice(dict, subtype)
            && find_subslice(dict, b"\n  /FormType ").is_none()
        {
            let end = at + subtype.len();
            out.extend_from_slice(&object[..end]);
            out.extend_from_slice(b"  /FormType 1\n");
            out.extend_from_slice(&object[end..]);
            return;
        }
    }
    out.extend_from_slice(object);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_patterns_keep_embedded_cells_and_nonroot_resources_unchanged() {
        let res =
            b"  /Resources <<\n    /Pattern <<\n      /po0 8 0 R\n      /po1 17 0 R\n    >>\n  >>";
        assert_eq!(root_patterns(res).unwrap(), [8, 17]);
        assert!(
            root_patterns(b"  /Resources <<\n    /XObject <<\n      /Pattern 3 0 R\n    >>\n  >>")
                .unwrap()
                .is_empty()
        );
        assert!(
            root_patterns(b"  /Resources <<\n    /Pattern <<\n      /po0 7 1 R\n    >>").is_err()
        );
        let cell = b"8 0 obj\n<<\n  /Type /Pattern\n  /PatternType 1\n  /Matrix [1 0 0 1 0 0]\n>>\nstream\n  /Matrix [4 0 0 4 0 0]\nendstream\nendobj";
        let mut out = Vec::new();
        write_page_pattern(&mut out, cell).unwrap();
        assert_eq!(out, cell);
        out.clear();
        let prefix =
            "17 0 obj\n<<\n  /Type /Pattern\n  /PatternType 2\n  /Shading 16 0 R\n  /Matrix [";
        let object = |values: &str| format!("{prefix}{values}]\n>>\nendobj");
        write_page_pattern(&mut out, object("4 2 -3 -8 5 20").as_bytes()).unwrap();
        assert_eq!(out, object("3 1.5 -2.25 -6 3.75 15").as_bytes());
        for bad in ["", "1 2 3 4 5", "1 0 0 1 0 NaN", "1 0 0 1 0 0 1"] {
            assert!(write_page_pattern(&mut Vec::new(), object(bad).as_bytes()).is_err());
        }
    }

    #[test]
    fn only_isolated_upright_fill_uses_point_space() {
        let glyph = b"q\nBT\n1 0 0 -1 33.75 9 Tm\n/fo0 7 Tf\n(A) Tj\nET\nQ\n";
        let rotated = b"q\nBT\n0 1 1 0 22 5 Tm\n/fo0 10 Tf\n(B) Tj\nET\nQ\n";
        let mut stream = b"q\n2 Tr\n".to_vec();
        stream.extend_from_slice(glyph);
        stream.extend_from_slice(b"Q\n");
        stream.extend_from_slice(rotated);
        stream.extend_from_slice(
            b"q\nBT\n1 0 0 -1 12 5 Tm\n/fo0 9 Tf\n(X) Tj\n1 0 0 -1 33 5 Tm\n(Y) Tj\nET\nQ\n",
        );
        stream.extend_from_slice(b"q\nBT\n1 0 0 -1 12 5 Tm\n/fo0 9 Tf\n(X) Tj\nET\n0 0 m\nS\nQ\n");
        let mut output = Vec::new();
        write_page_operators(&mut output, &[stream.as_slice(), glyph].concat());
        assert!(output.starts_with(&stream));
        assert_eq!(&output[stream.len()..], b"q\n1.3333333333333335 0 0 1.3333333333333335 33.75 9 cm\nBT\n0.75 0 0 -0.75 0 0 Tm\n/fo0 7 Tf\n(A) Tj\nET\nQ\n");
    }

    #[test]
    fn root_with_different_clipping_transform_or_group_cannot_be_promoted() {
        let page = PagePlacement {
            page: Ref::new(3),
            root: Ref::new(4),
            width: 100.,
            height: 50.,
        };
        let root = "4 0 obj\n<<\n  /Length 3\n  /Type /XObject\n  /Subtype /Form\n  /BBox [0 0 100 50]\n  /Matrix [0.01 0 0 0.02 0 0]\n  /Resources <<\n    /Font <<\n      /fo0 5 0 R\n    >>\n  >>\n>>\nstream\nq\nQ\nendstream\nendobj\n";
        let (resources, content) = split_root(root.as_bytes(), &page).unwrap();
        assert_eq!(content, b"q\nQ");
        assert!(resources.ends_with(b"/fo0 5 0 R\n    >>\n  >>"));
        for modified in [
            root.replace("100 50", "99 50"),
            root.replace("0.02 0 0", "0.02 1 0"),
            root.replace("/Resources", "/Group << /S /Transparency >>\n  /Resources"),
            root.replace("/Length 3", "/Length 30"),
        ] {
            assert!(split_root(modified.as_bytes(), &page).is_err());
        }
    }

    #[test]
    fn nested_forms_get_one_form_type_without_touching_stream_data() {
        let data = b"\n  /Subtype /Form\n9 0 obj\nendstream\nendobj";
        let mut object =
            b"5 0 obj\n<<\n  /Type /XObject\n  /Subtype /Form\n  /BBox [0 0 1 1]\n>>\nstream\n"
                .to_vec();
        object.extend_from_slice(data);
        let mut once = Vec::new();
        write_with_form_type(&mut once, &object);
        assert!(once.ends_with(data));
        assert!(find_subslice(&once, b"/Subtype /Form\n  /FormType 1\n  /BBox").is_some());
        let mut twice = Vec::new();
        write_with_form_type(&mut twice, &once);
        assert_eq!(once, twice);
    }
}
