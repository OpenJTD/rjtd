//! Share the same projected paint and stops between SVG, PDF and the
//! page layer tree. Grouped two-stop fills keep their original field.
use super::*;
use std::fmt::Write;

#[derive(Debug, Clone)]
pub(super) enum Shading {
    Vertical(String),
    Positioned(RecordedGradient),
}

impl Shading {
    pub(super) fn push_svg(&self, out: &mut String, id: &str, fill: &str) {
        let g = match self {
            Self::Positioned(g) => g,
            Self::Vertical(end) => {
                let _ = write!(
                    out,
                    r#"<defs><linearGradient id="{id}" x1="0%" x2="0%" y1="0%" y2="100%"><stop offset="0%" stop-color="{fill}"/><stop offset="100%" stop-color="{end}"/></linearGradient></defs>"#
                );
                return;
            }
        };
        let [x, y] = g.from;
        let [u, v] = g.to;
        let (kind, attrs) = if g.radial {
            let r = (x - u).hypot(y - v);
            (
                "radialGradient",
                format!(r#"cx="{x:.3}" cy="{y:.3}" r="{r:.3}""#),
            )
        } else {
            (
                "linearGradient",
                format!(r#"x1="{x:.3}" y1="{y:.3}" x2="{u:.3}" y2="{v:.3}""#),
            )
        };
        let _ = write!(
            out,
            r#"<defs><{kind} id="{id}" gradientUnits="userSpaceOnUse" {attrs}>"#
        );
        for (offset, rgb) in &g.stops {
            let _ = write!(
                out,
                r##"<stop offset="{offset}%" stop-color="#{rgb:06x}"/>"##
            );
        }
        let _ = write!(out, "</{kind}></defs>");
    }

    pub(super) fn json(&self) -> String {
        let g = match self {
            Self::Vertical(end) => return format!(",\"verticalGradientEnd\":{}", json_string(end)),
            Self::Positioned(g) => g,
        };
        let kind = if g.radial { "radial" } else { "linear" };
        let [x, y] = g.from;
        let [u, v] = g.to;
        let mut out = format!(
            r#","gradient":{{"kind":"{kind}","units":"userSpaceOnUse","from":[{x:.3},{y:.3}],"to":[{u:.3},{v:.3}],"stops":["#
        );
        for (i, (offset, rgb)) in g.stops.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, r##"{{"percent":{offset},"color":"#{rgb:06x}"}}"##);
        }
        out.push_str("]}");
        out
    }
}
