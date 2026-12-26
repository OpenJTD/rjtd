use super::fonts::{add_font_fallbacks, create_fontdb};
use super::patch::ensure_pdf_form_xobject_form_types;
use super::safety::{scrub_embedded_pdf_eof_markers, validate_pdf_preview_safety};
use std::borrow::Cow;

/// Measure and paint the same shaped runs. Changing the kana chunks only
/// after measuring would leave the next run at the previous, shorter advance.
fn pdf_page_tree(svg: &str, options: &usvg::Options) -> Result<usvg::Tree, String> {
    let mut source = add_font_fallbacks(svg);
    if source.contains("data-bold-paint-candidate=\"true\"")
        || source.contains(['\u{ff9e}', '\u{ff9f}'])
    {
        source = prepare_pdf_text(&source, options)?;
    }
    usvg::Tree::from_str(&source, options).map_err(|error| format!("SVG parse failed: {error}"))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn svgs_to_pdf(
    svg_pages: &[String],
    core: Option<&rjtd_model::DocumentCore>,
) -> Result<Vec<u8>, String> {
    if svg_pages.is_empty() {
        return Err("no pages to export".to_string());
    }

    let options = usvg::Options {
        fontdb: std::sync::Arc::new(create_fontdb()),
        ..Default::default()
    };

    use pdf_writer::{Finish, Pdf, Ref};
    use std::collections::HashMap;

    let mut alloc = Ref::new(1);
    let catalog_ref = alloc.bump();
    let page_tree_ref = alloc.bump();

    struct PageData {
        chunk: pdf_writer::Chunk,
        svg_ref: Ref,
        width: f32,
        height: f32,
    }

    let mut page_datas = Vec::new();

    for (page, svg) in svg_pages.iter().enumerate() {
        let mut tree = pdf_page_tree(svg, &options)?;
        if let Some(core) = core {
            let mut widths = std::collections::BTreeMap::new();
            for unit in core
                .page_text_advance_targets(page as u32)
                .map_err(|e| e.to_string())?
            {
                if let Some(usvg::Node::Text(text)) =
                    tree.node_by_id(&format!("rjtd-text-advance-{unit}"))
                {
                    widths.insert(unit, text.bounding_box().width());
                }
            }
            for (unit, _) in core
                .page_word_justification_targets(page as u32)
                .map_err(|e| e.to_string())?
            {
                if let Some(usvg::Node::Text(text)) =
                    tree.node_by_id(&format!("rjtd-word-spacing-{unit}"))
                {
                    widths.insert(unit, text.bounding_box().width());
                }
            }
            if !widths.is_empty() {
                let resolved = core
                    .render_page_svg_with_text_widths(page as u32, &widths)
                    .map_err(|e| e.to_string())?;
                tree = pdf_page_tree(&resolved, &options)?;
            }
        }
        let (chunk, svg_ref) = svg2pdf::to_chunk(&tree, svg2pdf::ConversionOptions::default())
            .map_err(|error| format!("SVG chunk conversion failed: {error:?}"))?;
        let dpi_ratio = 72.0 / 96.0;
        page_datas.push(PageData {
            chunk,
            svg_ref,
            width: tree.size().width() * dpi_ratio,
            height: tree.size().height() * dpi_ratio,
        });
    }

    let mut page_refs = Vec::new();
    let mut renumbered_chunks = Vec::new();
    let mut svg_refs_remapped = Vec::new();

    for page_data in &page_datas {
        let page_ref = alloc.bump();
        page_refs.push(page_ref);
        let mut map = HashMap::new();
        let renumbered = page_data
            .chunk
            .renumber(|old| *map.entry(old).or_insert_with(|| alloc.bump()));
        let remapped_svg_ref = map
            .get(&page_data.svg_ref)
            .copied()
            .unwrap_or(page_data.svg_ref);
        renumbered_chunks.push(renumbered);
        svg_refs_remapped.push(remapped_svg_ref);
    }

    let mut pdf = Pdf::new();
    pdf.set_version(1, 4);
    pdf.catalog(catalog_ref).pages(page_tree_ref);
    pdf.pages(page_tree_ref)
        .count(page_refs.len() as i32)
        .kids(page_refs.iter().copied());

    let svg_name = pdf_writer::Name(b"S1");
    for (index, page_data) in page_datas.iter().enumerate() {
        let page_ref = page_refs[index];
        let content_ref = alloc.bump();
        let svg_ref = svg_refs_remapped[index];

        let mut page = pdf.page(page_ref);
        page.media_box(pdf_writer::Rect::new(
            0.0,
            0.0,
            page_data.width,
            page_data.height,
        ));
        page.parent(page_tree_ref);
        page.contents(content_ref);

        let mut resources = page.resources();
        resources.proc_sets_all();
        resources.x_objects().pair(svg_name, svg_ref);
        resources.finish();
        page.finish();

        let mut content = pdf_writer::Content::new();
        content.save_state();
        content.set_fill_rgb(1.0, 1.0, 1.0);
        content.rect(0.0, 0.0, page_data.width, page_data.height);
        content.fill_nonzero();
        content.restore_state();
        content.save_state();
        content.transform([page_data.width, 0.0, 0.0, page_data.height, 0.0, 0.0]);
        content.x_object(svg_name);
        content.restore_state();
        pdf.stream(content_ref, &content.finish());
    }

    for chunk in &renumbered_chunks {
        pdf.extend(chunk);
    }

    let info_ref = alloc.bump();
    pdf.document_info(info_ref)
        .producer(pdf_writer::TextStr("rjtd"));

    let mut bytes = pdf.finish();
    scrub_embedded_pdf_eof_markers(&mut bytes);
    ensure_pdf_form_xobject_form_types(&mut bytes)?;
    validate_pdf_preview_safety(&bytes)?;
    Ok(bytes)
}

/// A halfwidth kana and its spacing sound mark can share one shaping cluster.
/// In that case usvg can give the first glyph an empty string, while svg2pdf
/// stores one Unicode mapping per glyph ID. Start a new horizontal text chunk
/// at the same baseline, retaining the original characters and current x.
fn separate_kana_marks(run: &str, tag_end: usize) -> Cow<'_, str> {
    let tag = &run[..tag_end];
    let body = &run[tag_end + 1..run.len() - "</text>".len()];
    if !body.contains(['\u{ff9e}', '\u{ff9f}'])
        || body.contains('<')
        || [
            " text-anchor=",
            " textLength=",
            " writing-mode=",
            " rotate=",
            " dy=",
            " dx=",
        ]
        .iter()
        .any(|name| tag.contains(name))
    {
        return Cow::Borrowed(run);
    }
    let Some((_, position)) = tag.split_once(" y=\"") else {
        return Cow::Borrowed(run);
    };
    let Some((y, _)) = position.split_once('"') else {
        return Cow::Borrowed(run);
    };
    if !y.parse::<f32>().is_ok_and(f32::is_finite) {
        return Cow::Borrowed(run);
    }
    let mut result = String::new();
    let mut cursor = 0;
    let mut previous_is_kana = false;
    for (at, ch) in body.char_indices() {
        if previous_is_kana && matches!(ch, '\u{ff9e}' | '\u{ff9f}') {
            let index = tag_end + 1 + at;
            result.push_str(&run[cursor..index]);
            result.push_str(&format!("<tspan y=\"{y}\">{ch}</tspan>"));
            cursor = index + ch.len_utf8();
        }
        previous_is_kana = matches!(ch, '\u{ff66}'..='\u{ff9d}');
    }
    if cursor == 0 {
        return Cow::Borrowed(run);
    }
    result.push_str(&run[cursor..]);
    Cow::Owned(result)
}

/// Prepare the model's flat, explicitly styled SVG runs for PDF shaping.
/// svg2pdf emits filled/stroked text twice. Keep the fill selectable and
/// outline only the synthetic stroke using the same font database.
pub(crate) fn prepare_pdf_text(svg: &str, options: &usvg::Options) -> Result<String, String> {
    let root_end = svg.find('>').ok_or("missing SVG opening tag")? + 1;
    let mut output = String::with_capacity(svg.len());
    let mut rest = svg;
    let mut index = 0;
    let horizontal = !svg.contains("writing-mode=\"vertical");
    while let Some(start) = rest.find("<text ") {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let close = rest.find("</text>").ok_or("missing SVG text closing tag")?;
        let end = close + "</text>".len();
        let tag_end = rest[..close]
            .find('>')
            .ok_or("missing SVG text opening tag")?;
        let text = &rest[..end];
        let prepared = if horizontal {
            separate_kana_marks(text, tag_end)
        } else {
            Cow::Borrowed(text)
        };
        let text = prepared.as_ref();
        if text[..tag_end].contains("data-bold-paint-candidate=\"true\"") {
            let replace_paint = |name: &str, value: &str| -> Result<String, String> {
                let attribute = format!(" {name}=\"");
                let start = text[..tag_end]
                    .find(&attribute)
                    .ok_or_else(|| format!("missing synthetic bold {name}"))?
                    + attribute.len();
                let end = start
                    + text[start..tag_end]
                        .find('"')
                        .ok_or("unterminated synthetic bold paint")?;
                Ok(format!("{}{value}{}", &text[..start], &text[end..]))
            };
            let stroke = replace_paint("fill", "none")?;
            let fragment = format!("{}{stroke}</svg>", &svg[..root_end]);
            let tree = usvg::Tree::from_str(&fragment, options)
                .map_err(|error| format!("Synthetic bold stroke parse failed: {error}"))?;
            let outlines = tree.to_string(&usvg::WriteOptions {
                id_prefix: Some(format!("rjtd-bold-outline-{index}-")),
                ..Default::default()
            });
            // Preserve paint order and parent transforms at the original run.
            output.push_str(&replace_paint("stroke", "none")?);
            output.push_str(&outlines);
            index += 1;
        } else {
            output.push_str(text);
        }
        rest = &rest[end..];
    }
    output.push_str(rest);
    Ok(output)
}
