use super::*;
use crate::*;

pub(crate) fn shanai_lan_document_text_projection(
    document: &Document,
    layout: PageLayout,
    page_number: usize,
) -> Option<ShanaiLanTextProjection> {
    if page_number != 1 || !document_has_shanai_lan_fdm_command_evidence(document) {
        return None;
    }

    let bytes = document_text_raw_stream(document)?;
    let style_resolver = DocumentTextStyleResolver::from_document_text_bytes(bytes);
    let map = map_document_text(bytes);
    let headers = ShanaiLanTextHeaders::from_map(bytes, &map);
    let max_extent_units = headers
        .max_extent
        .unwrap_or(0x0118)
        .saturating_sub(SHANAI_LAN_TEXT_GRID_EXTENT_GUTTER_UNITS)
        .max(1);
    let viewport = fdm_projection_viewport(layout);
    let grid_unit_px = viewport.width / f32::from(max_extent_units);
    let scale_y = layout.height_px() / SHANAI_LAN_REFERENCE_PAGE_HEIGHT_PX;
    let fallback_font_units = 12u16;
    let line_height_px =
        f32::from(fallback_font_units) * SHANAI_LAN_TEXT_GROUP_LINE_HEIGHT_FACTOR * scale_y;
    let mut slots = Vec::new();

    for entry in map
        .entries()
        .iter()
        .filter(|entry| entry.kind() == DocumentTextMapKind::TextRun)
    {
        let fragments = shanai_lan_visible_text_fragments(entry.text());
        if fragments.is_empty() {
            continue;
        }
        let source_span = TextSourceSpan::from_document_text_entry(entry);
        let line_header = shanai_lan_line_header_for_text_entry(bytes, entry);
        let group_index = headers.group_for(entry.byte_start());
        let leading_units = leading_display_units(entry.text());
        let line_offset_units = line_header
            .as_ref()
            .map(|header| header.offset_units)
            .unwrap_or_default();
        let font_size_units = line_header
            .as_ref()
            .map(|header| header.font_size_units)
            .unwrap_or(fallback_font_units);
        let font_size = f32::from(font_size_units) * SHANAI_LAN_TEXT_FONT_SIZE_SCALE * scale_y;
        let y = group_index
            .map(|index| viewport.y + (index as f32 + 1.0) * line_height_px)
            .unwrap_or(viewport.y);
        let line_header_hex = line_header
            .as_ref()
            .and_then(|header| bytes.get(header.start..header.end))
            .map(hex_bytes)
            .unwrap_or_default();
        let line_header_raw_words = line_header
            .as_ref()
            .map(|header| header.raw_words)
            .unwrap_or([0; 12]);
        let line_header_same_segment_group_run = line_header.as_ref().and_then(|header| {
            group_index.and_then(|group_index| {
                shanai_lan_line_header_same_segment_group_run(
                    &headers.lines,
                    group_index,
                    header.offset_units,
                    header.extent_units,
                )
            })
        });
        let fragment_count = fragments.len();
        let parent_text_unit_count = entry.text().encode_utf16().count();
        for (fragment_index, fragment) in fragments.iter().enumerate() {
            let fragment_grid_units = fragment.fragment_start_units.saturating_mul(2);
            let x = viewport.x
                + (f32::from(line_offset_units)
                    + leading_units.saturating_mul(2) as f32
                    + fragment_grid_units as f32)
                    * grid_unit_px;
            let fragment_source_span = source_span
                .subspan_by_units(fragment.source_start_units, fragment.source_end_units);
            let property_15_color_candidate =
                document_text_property_15_color_candidate(&style_resolver, &fragment_source_span);
            let fill = property_15_color_candidate
                .as_ref()
                .map(|candidate| candidate.css_color)
                .unwrap_or_else(fallback_text_fill_color);
            let fill_basis = property_15_color_candidate
                .as_ref()
                .map(|_| DOCUMENT_TEXT_PROPERTY_15_COLOR_BASIS)
                .unwrap_or("default-text-fill");
            let previous_gap_units = (fragment_index > 0).then(|| {
                fragment
                    .source_start_units
                    .saturating_sub(fragments[fragment_index - 1].source_end_units)
            });
            let next_gap_units = (fragment_index + 1 < fragment_count).then(|| {
                fragments[fragment_index + 1]
                    .source_start_units
                    .saturating_sub(fragment.source_end_units)
            });
            let text_count_range_evidence =
                shanai_lan_text_count_range_evidence(document, &fragment_source_span);
            let style_link_evidence = shanai_lan_text_style_link_evidence(
                document,
                bytes,
                entry,
                group_index.map(|index| headers.group_offsets[index]),
                &text_count_range_evidence,
            );
            slots.push(ShanaiLanTextSlot {
                text: fragment.text.clone(),
                x,
                y,
                font_size,
                fill,
                fill_basis,
                document_text_property_15_color_candidate: property_15_color_candidate,
                style_link_evidence,
                source_span: fragment_source_span,
                fragment_context: ShanaiLanTextRunFragmentContext {
                    parent_source_span: source_span.clone(),
                    parent_text_unit_count,
                    fragment_index,
                    fragment_count,
                    fragment_source_start_units: fragment.source_start_units,
                    fragment_source_end_units: fragment.source_end_units,
                    previous_gap_units,
                    next_gap_units,
                    style_boundary_proven: false,
                    promotion_blocked_reason: "document-text-fragment-style-boundary-unproven",
                },
                text_count_range_evidence,
                group_index,
                line_offset_units,
                leading_units,
                fragment_start_units: fragment.fragment_start_units,
                split_from_text_run: fragment.split_from_text_run,
                line_header_hex: line_header_hex.clone(),
                line_header_raw_words,
                line_header_same_segment_group_run,
                line_header_same_segment_group_run_text_slot_count: None,
                line_header_same_segment_group_run_distinct_text_group_count: None,
            });
        }
    }

    attach_shanai_lan_line_header_same_segment_text_peer_counts(&mut slots);

    (!slots.is_empty()).then_some(ShanaiLanTextProjection {
        source: "/DocumentText",
        projection_kind: "documentTextGroupLineProjection",
        grid_unit_px,
        line_height_px,
        slots,
    })
}

pub(crate) fn attach_shanai_lan_line_header_same_segment_text_peer_counts(
    slots: &mut [ShanaiLanTextSlot],
) {
    let mut peer_counts = BTreeMap::<(u16, u16, usize, usize), (usize, BTreeSet<usize>)>::new();
    for slot in slots.iter() {
        let Some(run) = slot.line_header_same_segment_group_run else {
            continue;
        };
        let key = (
            run.offset_units,
            run.extent_units,
            run.start_group_index,
            run.end_group_index,
        );
        let entry = peer_counts.entry(key).or_default();
        entry.0 += 1;
        if let Some(group_index) = slot.group_index {
            entry.1.insert(group_index);
        }
    }

    for slot in slots.iter_mut() {
        let Some(run) = slot.line_header_same_segment_group_run else {
            continue;
        };
        let key = (
            run.offset_units,
            run.extent_units,
            run.start_group_index,
            run.end_group_index,
        );
        if let Some((text_slot_count, group_indexes)) = peer_counts.get(&key) {
            slot.line_header_same_segment_group_run_text_slot_count = Some(*text_slot_count);
            slot.line_header_same_segment_group_run_distinct_text_group_count =
                Some(group_indexes.len());
        }
    }
}

pub(crate) fn shanai_lan_document_text_line_rule_projection(
    document: &Document,
    layout: PageLayout,
    page_number: usize,
) -> Option<ShanaiLanLineRuleProjection> {
    if page_number != 1 || !document_has_shanai_lan_fdm_command_evidence(document) {
        return None;
    }

    let bytes = document_text_raw_stream(document)?;
    let line_mark_intervals = shanai_lan_line_mark_intervals(document);
    let line_mark_profile = shanai_lan_line_mark_profile(document);
    shanai_lan_document_text_line_rule_projection_from_bytes(
        bytes,
        layout,
        &line_mark_intervals,
        line_mark_profile,
    )
}

pub(crate) fn shanai_lan_document_text_line_rule_projection_from_bytes(
    bytes: &[u8],
    layout: PageLayout,
    line_mark_intervals: &[ShanaiLanLineMarkInterval],
    line_mark_profile: &'static str,
) -> Option<ShanaiLanLineRuleProjection> {
    let map = map_document_text(bytes);
    let headers = ShanaiLanTextHeaders::from_map(bytes, &map);
    let document_text_group_count = headers.group_offsets.len();
    let document_text_line_header_count = headers.lines.len();
    let raw_max_extent_units = headers.max_extent.unwrap_or(0x0118);
    let max_extent_units = raw_max_extent_units
        .saturating_sub(SHANAI_LAN_TEXT_GRID_EXTENT_GUTTER_UNITS)
        .max(1);
    let viewport = fdm_projection_viewport(layout);
    let grid_unit_px = viewport.width / f32::from(max_extent_units);
    let scale_y = layout.height_px() / SHANAI_LAN_REFERENCE_PAGE_HEIGHT_PX;
    let line_height_px = 12.0 * SHANAI_LAN_TEXT_GROUP_LINE_HEIGHT_FACTOR * scale_y;
    let mut rules = Vec::new();
    let mut anchor_units = BTreeSet::new();
    let mut skipped_inline_line_header_count = 0usize;

    for line in headers.lines.iter().filter(|line| line.skipped_inline) {
        let header = line.header;
        let group_index = line.group_index;
        if header.extent_units.saturating_sub(header.offset_units)
            < SHANAI_LAN_LINE_RULE_MIN_SEGMENT_UNITS
        {
            continue;
        }
        let x1 = viewport.x + f32::from(header.offset_units) * grid_unit_px;
        let x2 = viewport.x + f32::from(header.extent_units) * grid_unit_px;
        let y = viewport.y + (group_index as f32 + 1.0) * line_height_px;
        let line_header_hex = bytes
            .get(header.start..header.end)
            .map(hex_bytes)
            .unwrap_or_default();
        let line_mark = shanai_lan_line_mark_for_header(line_mark_intervals, &header);
        anchor_units.insert(header.offset_units);
        anchor_units.insert(header.extent_units);
        skipped_inline_line_header_count += 1;
        rules.push(ShanaiLanLineRule {
            x1,
            y1: y,
            x2,
            y2: y,
            orientation: "horizontal",
            candidate_source: "skippedInlineLineHeader",
            source_span: TextSourceSpan::new(
                header.start,
                header.end,
                header.start / 2,
                header.end / 2,
            ),
            group_index,
            end_group_index: group_index,
            line_offset_units: header.offset_units,
            line_extent_units: header.extent_units,
            line_header_hex,
            line_header_raw_words: header.raw_words,
            line_mark,
        });
    }
    append_shanai_lan_vertical_anchor_line_rules(
        bytes,
        &headers.lines,
        raw_max_extent_units,
        &anchor_units,
        viewport,
        grid_unit_px,
        line_height_px,
        &mut rules,
        line_mark_intervals,
    );

    (!rules.is_empty()).then_some(ShanaiLanLineRuleProjection {
        source: "/DocumentText",
        projection_kind: "documentTextLineRuleProjection",
        line_mark_profile,
        line_mark_interval_count: line_mark_intervals.len(),
        document_text_group_count,
        document_text_line_header_count,
        skipped_inline_line_header_count,
        grid_unit_px,
        line_height_px,
        stroke_width: SHANAI_LAN_LINE_RULE_STROKE_WIDTH_PX * scale_y,
        rules,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append_shanai_lan_vertical_anchor_line_rules(
    bytes: &[u8],
    line_headers: &[ShanaiLanLineHeaderInGroup],
    raw_max_extent_units: u16,
    anchor_units: &BTreeSet<u16>,
    viewport: FdmProjectionViewport,
    grid_unit_px: f32,
    line_height_px: f32,
    rules: &mut Vec<ShanaiLanLineRule>,
    line_mark_intervals: &[ShanaiLanLineMarkInterval],
) {
    let hidden_groups = rules
        .iter()
        .filter(|rule| rule.orientation == "horizontal")
        .map(|rule| rule.group_index)
        .collect::<BTreeSet<_>>();
    let Some(first_hidden_group) = hidden_groups.iter().next().copied() else {
        return;
    };
    let Some(last_hidden_group) = hidden_groups.iter().next_back().copied() else {
        return;
    };

    let min_group = first_hidden_group.saturating_sub(4);
    let max_group = last_hidden_group.saturating_add(1);

    for anchor_unit in anchor_units {
        if *anchor_unit == 0 || *anchor_unit == raw_max_extent_units {
            continue;
        }

        let mut support_by_group = BTreeMap::new();
        for line_header in line_headers.iter().filter(|line_header| {
            (min_group..=max_group).contains(&line_header.group_index)
                && (line_header.header.offset_units == *anchor_unit
                    || line_header.header.extent_units == *anchor_unit)
        }) {
            support_by_group
                .entry(line_header.group_index)
                .or_insert(*line_header);
        }

        let mut run_start: Option<ShanaiLanLineHeaderInGroup> = None;
        let mut previous: Option<ShanaiLanLineHeaderInGroup> = None;
        for line_header in support_by_group.values().copied() {
            match previous {
                Some(previous_header)
                    if line_header.group_index == previous_header.group_index + 1 =>
                {
                    previous = Some(line_header);
                }
                Some(previous_header) => {
                    push_shanai_lan_vertical_anchor_line_rule(
                        bytes,
                        viewport,
                        grid_unit_px,
                        line_height_px,
                        *anchor_unit,
                        run_start.unwrap_or(previous_header),
                        previous_header,
                        rules,
                        line_mark_intervals,
                    );
                    run_start = Some(line_header);
                    previous = Some(line_header);
                }
                None => {
                    run_start = Some(line_header);
                    previous = Some(line_header);
                }
            }
        }
        if let (Some(run_start), Some(previous)) = (run_start, previous) {
            push_shanai_lan_vertical_anchor_line_rule(
                bytes,
                viewport,
                grid_unit_px,
                line_height_px,
                *anchor_unit,
                run_start,
                previous,
                rules,
                line_mark_intervals,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_shanai_lan_vertical_anchor_line_rule(
    bytes: &[u8],
    viewport: FdmProjectionViewport,
    grid_unit_px: f32,
    line_height_px: f32,
    anchor_unit: u16,
    run_start: ShanaiLanLineHeaderInGroup,
    run_end: ShanaiLanLineHeaderInGroup,
    rules: &mut Vec<ShanaiLanLineRule>,
    line_mark_intervals: &[ShanaiLanLineMarkInterval],
) {
    if run_end.group_index <= run_start.group_index {
        return;
    }
    let x = viewport.x + f32::from(anchor_unit) * grid_unit_px;
    let y1 = viewport.y + (run_start.group_index as f32 + 1.0) * line_height_px;
    let y2 = viewport.y + (run_end.group_index as f32 + 1.0) * line_height_px;
    let source_start = run_start.header.start.min(run_end.header.start);
    let source_end = run_start.header.end.max(run_end.header.end);
    let line_header_hex = bytes
        .get(run_start.header.start..run_start.header.end)
        .map(hex_bytes)
        .unwrap_or_default();
    let line_mark = shanai_lan_line_mark_for_header(line_mark_intervals, &run_start.header);
    rules.push(ShanaiLanLineRule {
        x1: x,
        y1,
        x2: x,
        y2,
        orientation: "vertical",
        candidate_source: "verticalAnchorRunFromLineHeaders",
        source_span: TextSourceSpan::new(
            source_start,
            source_end,
            source_start / 2,
            source_end / 2,
        ),
        group_index: run_start.group_index,
        end_group_index: run_end.group_index,
        line_offset_units: anchor_unit,
        line_extent_units: anchor_unit,
        line_header_hex,
        line_header_raw_words: run_start.header.raw_words,
        line_mark,
    });
}

/// Bound layout evidence to the same content and record boundaries as the
/// source map. Some line declarations belong to skipped inline controls.
#[derive(Default)]
pub(crate) struct ShanaiLanTextHeaders {
    pub(crate) group_offsets: Vec<usize>,
    pub(crate) lines: Vec<ShanaiLanLineHeaderInGroup>,
    pub(crate) max_extent: Option<u16>,
}

impl ShanaiLanTextHeaders {
    pub(crate) fn from_map(bytes: &[u8], map: &DocumentTextMap) -> Self {
        let mut headers = Self::default();
        let mut cells = Vec::new();
        for record in map.records() {
            let start = record.source_span().byte_start();
            match record.class() {
                0x10 => headers.group_offsets.push(start),
                0x30 => {
                    if let Some(header) = shanai_lan_line_header_at(bytes, start) {
                        cells.push((header, false));
                    }
                }
                _ => {}
            }
        }
        // A broken length echo can still separate two groups in the observed
        // layout. Retain the marker for numbering only. Never use its fields.
        let end = map
            .content_span()
            .map_or(bytes.len(), |span| span.byte_end());
        let content = &bytes[..end];
        let group_marker = |offset: usize| content[offset..].starts_with(&[0, 0x1c, 0, 0x10]);
        if map.content_span().is_none() && group_marker(0) {
            headers.group_offsets.push(0);
        }
        for entry in map.entries() {
            if entry.code() == Some(0x1c) && group_marker(entry.byte_start()) {
                headers.group_offsets.push(entry.byte_start());
            } else if entry.kind() == DocumentTextMapKind::SkippedInlineText {
                let mut offset = entry.byte_start();
                while offset + 24 <= entry.byte_end() {
                    if let Some(header) = shanai_lan_line_header_at(bytes, offset) {
                        cells.push((header, true));
                        offset = header.end;
                    } else {
                        offset += 2;
                    }
                }
            }
        }
        headers.group_offsets.sort_unstable();
        headers.group_offsets.dedup();
        cells.sort_unstable_by_key(|(header, _)| header.start);
        for (header, skipped_inline) in cells {
            headers.max_extent = Some(headers.max_extent.unwrap_or(0).max(header.extent_units));
            if let Some(group_index) = headers.group_for(header.start) {
                headers.lines.push(ShanaiLanLineHeaderInGroup {
                    skipped_inline,
                    group_index,
                    header,
                });
            }
        }
        headers
    }

    fn group_for(&self, byte_offset: usize) -> Option<usize> {
        self.group_offsets
            .partition_point(|offset| *offset < byte_offset)
            .checked_sub(1)
    }
}

pub(crate) fn shanai_lan_line_header_for_text_entry(
    bytes: &[u8],
    entry: &DocumentTextMapEntry,
) -> Option<ShanaiLanLineHeader> {
    let search_start = entry.byte_start().saturating_sub(64);
    let mut offset = entry.byte_start().saturating_sub(2);
    while offset >= search_start && offset + 24 <= bytes.len() {
        if let Some(header) = shanai_lan_line_header_at(bytes, offset)
            && header.end <= entry.byte_start()
        {
            return Some(header);
        }
        if offset < 2 {
            break;
        }
        offset -= 2;
    }
    None
}

pub(crate) fn shanai_lan_visible_text_fragments(text: &str) -> Vec<ShanaiLanTextFragment> {
    let characters = text.chars().collect::<Vec<_>>();
    let mut visible_start = 0usize;
    while visible_start < characters.len()
        && matches!(
            characters[visible_start],
            ' ' | '\u{3000}' | '\n' | '\r' | '\t'
        )
    {
        visible_start += 1;
    }

    let mut visible_end = characters.len();
    while visible_end > visible_start
        && matches!(
            characters[visible_end - 1],
            ' ' | '\u{3000}' | '\n' | '\r' | '\t'
        )
    {
        visible_end -= 1;
    }

    if visible_start >= visible_end {
        return Vec::new();
    }

    let visible_text = characters[visible_start..visible_end]
        .iter()
        .collect::<String>();
    if visible_text.trim_matches(|character| matches!(character, ' ' | '\u{3000}')) == "#" {
        return Vec::new();
    }

    let mut ranges = Vec::new();
    let mut fragment_start = visible_start;
    let mut offset = visible_start;
    while offset < visible_end {
        if matches!(characters[offset], ' ' | '\u{3000}') {
            let gap_start = offset;
            let mut gap_end = offset;
            while gap_end < visible_end && matches!(characters[gap_end], ' ' | '\u{3000}') {
                gap_end += 1;
            }
            let gap_units = shanai_lan_spacing_units_for_chars(&characters[gap_start..gap_end]);
            if gap_units >= SHANAI_LAN_TEXT_FRAGMENT_GAP_UNITS
                && fragment_start < gap_start
                && gap_end < visible_end
            {
                ranges.push((fragment_start, gap_start));
                fragment_start = gap_end;
            }
            offset = gap_end;
        } else {
            offset += 1;
        }
    }
    if fragment_start < visible_end {
        ranges.push((fragment_start, visible_end));
    }

    let split_from_text_run = ranges.len() > 1;
    ranges
        .into_iter()
        .filter_map(|(start, end)| {
            let fragment_text = characters[start..end].iter().collect::<String>();
            let trimmed =
                fragment_text.trim_matches(|character| matches!(character, ' ' | '\u{3000}'));
            if trimmed.is_empty() || trimmed == "#" {
                return None;
            }
            Some(ShanaiLanTextFragment {
                text: trimmed.to_string(),
                source_start_units: utf16_units_for_chars(&characters[..start]),
                source_end_units: utf16_units_for_chars(&characters[..end]),
                fragment_start_units: shanai_lan_spacing_units_for_chars(
                    &characters[visible_start..start],
                ),
                split_from_text_run,
            })
        })
        .collect()
}

pub(crate) fn shanai_lan_spacing_units_for_chars(characters: &[char]) -> usize {
    characters
        .iter()
        .map(|character| match character {
            '\u{3000}' => 2,
            '\t' => APP_TAB_COLUMNS,
            _ => character.len_utf16(),
        })
        .sum()
}
