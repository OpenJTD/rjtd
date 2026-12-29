//! Background ink on a horizontal source run. Keep the observed screen
//! and its extents separate from decoded character and cell properties.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};

pub(crate) struct Shading {
    unit: usize,
    bounds: [f32; 4],
    color: String,
    screen: bool,
    cell: bool,
}

impl RecordedSlot {
    pub(crate) fn shading(
        self,
        resolver: Option<&DocumentTextStyleResolver>,
        fragment: &PageLayerTextFragment,
        x: f32,
        font: f32,
    ) -> Option<Shading> {
        if !matches!(self.kind, SlotKind::Flow | SlotKind::Spaced(_))
            || self.has_grid_advance()
            || fragment.text.is_empty()
        {
            return None;
        }
        let span = fragment.source_span.as_ref()?;
        let resolver = resolver?;
        let unit = span.unit_start();
        let value = |k| resolver.uniform_value_in_range(unit, span.unit_end(), k);
        let (U8(mode @ (100 | 103)), U32(ink @ 0..=0xffffff), U32(0x80000000)) =
            (value(12)?, value(16)?, value(20)?)
        else {
            return None;
        };
        let [r, g, b, _] = ink.to_le_bytes();
        let color = format!("#{r:02x}{g:02x}{b:02x}");
        // Printed screens extend roughly 0.4 mm above and below the
        // saved em. A trailing space is part of the painted span.
        let pad = hundredth_millimeters_to_css_px(40);
        let y = hundredth_millimeters_to_css_px(self.top) - pad;
        let height = hundredth_millimeters_to_css_px(u32::from(self.font)) + 2. * pad;
        let right = hundredth_millimeters_to_css_px(self.x.checked_add(self.width)?);
        let width = self
            .spacing()
            .map_or_else(
                || font * 0.5 * text_display_column_width(&fragment.text) as f32,
                |spacing| spacing.width(&fragment.text, font),
            )
            .min(right - x);
        if width <= 0. || y < 0. || !x.is_finite() {
            return None;
        }
        Some(Shading {
            unit,
            bounds: [x, y, width, height],
            color,
            screen: mode == 103,
            cell: false,
        })
    }
}

impl Shading {
    pub(crate) fn push_svg(&self, svg: &mut String, page: usize) {
        let [x, y, w, h] = self.bounds;
        let color = &self.color;
        // The 600 dpi reference screen repeats two staggered 4x4 dots
        // every 16x16 device pixels. Use equivalent CSS lengths.
        let fill = if self.screen {
            let key = format!("run-screen-{page}-{}", self.unit);
            svg.push_str(&format!(r#"<defs><pattern id="{key}" patternUnits="userSpaceOnUse" width="2.56" height="2.56"><path fill="{color}" d="M0 0h.64v.64H0Z M1.28 1.28h.64v.64h-.64Z"/></pattern></defs>"#));
            format!("url(#{key})")
        } else {
            color.clone()
        };
        svg.push_str(&format!(r#"<rect class="rjtd-recorded-shading" data-source-unit-start="{}" data-decoded="false" data-reference-backed="true" x="{x:.3}" y="{y:.3}" width="{w:.3}" height="{h:.3}" fill="{fill}"/>"#,self.unit));
    }
    pub(crate) fn push_layer(&self, out: &mut String) {
        let [x, y, w, h] = self.bounds;
        let kind = if self.cell {
            "recordedCellShading"
        } else {
            "recordedRunShading"
        };
        let mode = if self.screen {
            "staggered-dots"
        } else {
            "solid"
        };
        out.push_str(&format!(r#"{{"type":"rect","projectionKind":"{kind}","source":"DocumentText","sourceUnitStart":{},"decoded":false,"geometryDecoded":false,"referenceBacked":true,"bbox":{{"x":{x:.3},"y":{y:.3},"width":{w:.3},"height":{h:.3}}},"fillColor":"{}","pattern":"{mode}"}}"#,self.unit,self.color));
    }
}

impl RecordedTableCell {
    // A screen on the cell header is distinct from highlighting a text run.
    // Do not extend a screen across a conflicting continuation.
    pub(crate) fn screen(&self, resolver: &DocumentTextStyleResolver) -> Option<Shading> {
        let mut ink = None;
        for &unit in &self.header_units {
            let read = |id| resolver.uniform_value_in_range(unit, unit + 1, id);
            let (U8(103), U32(color @ 0..=0xffffff), U32(0x80000000)) =
                (read(12)?, read(16)?, read(20)?)
            else {
                return None;
            };
            if ink.replace(color).is_some_and(|old| old != color) {
                return None;
            }
        }
        let [r, g, b, _] = ink?.to_le_bytes();
        Some(Shading {
            unit: *self.header_units.first()?,
            bounds: self.bounds,
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            screen: true,
            cell: true,
        })
    }
}
