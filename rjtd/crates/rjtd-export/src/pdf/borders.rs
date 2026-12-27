use std::{borrow::Cow, collections::BTreeMap};
use usvg::roxmltree::{Document, Node};

const RULES: &str = "rjtd-native-rule-borders";
const TABLE: &str = "rjtd-native-control-table-border";

/// PDFKit interprets separately painted vertical rules as page columns.
/// Batch only equal-span vertical strokes within one flat, identically
/// painted table group. Keep public SVG and layer source addresses intact.
pub(super) fn group_table_rules(svg: &str) -> Result<Cow<'_, str>, String> {
    if !svg.contains(RULES) && !svg.contains(TABLE) {
        return Ok(Cow::Borrowed(svg));
    }
    let doc = Document::parse(svg).map_err(|e| format!("SVG parse failed: {e}"))?;
    let mut output = String::with_capacity(svg.len());
    let mut cursor = 0;
    for group in doc
        .descendants()
        .filter(|n| n.has_tag_name("g") && matches!(n.attribute("class"), Some(RULES | TABLE)))
    {
        let Some(lines) = group
            .children()
            .filter(Node::is_element)
            .map(Rule::read)
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        for run in lines.chunk_by(|a, b| a.paint == b.paint) {
            let mut paths = BTreeMap::new();
            for rule in run.iter().filter(|r| r.vertical) {
                paths
                    .entry((rule.y, rule.end))
                    .or_insert_with(Vec::new)
                    .push(rule.x);
            }
            for rule in run.iter().filter(|r| r.vertical) {
                let xs = paths.get_mut(&(rule.y, rule.end)).unwrap();
                if xs.len() == 1 {
                    continue;
                }
                output.push_str(&svg[cursor..rule.range.start]);
                cursor = rule.range.end;
                if !xs.is_empty() {
                    output.push_str("<path fill=\"none\" d=\"");
                    for x in xs.drain(..) {
                        output.push_str(&format!("M{x} {}V{}", rule.y, rule.end));
                    }
                    output.push_str("\" ");
                    output.push_str(rule.paint);
                    output.push_str("/>");
                }
            }
        }
    }
    output.push_str(&svg[cursor..]);
    Ok(Cow::Owned(output))
}

struct Rule<'a> {
    range: std::ops::Range<usize>,
    x: &'a str,
    y: &'a str,
    end: &'a str,
    vertical: bool,
    paint: &'a str,
}

impl<'a> Rule<'a> {
    fn read(node: Node<'a, '_>) -> Option<Self> {
        // Accept just the model's two line formats, never transformed,
        // clipped, translucent or independently styled strokes.
        if !node.has_tag_name("line")
            || node.has_children()
            || node.attributes().any(|a| {
                !matches!(
                    a.name(),
                    "data-source-unit"
                        | "data-direction"
                        | "x1"
                        | "y1"
                        | "x2"
                        | "y2"
                        | "stroke"
                        | "stroke-width"
                        | "stroke-dasharray"
                )
            })
        {
            return None;
        }
        let x = node.attribute("x1")?;
        let x2 = node.attribute("x2")?;
        let y = node.attribute("y1")?;
        let end = node.attribute("y2")?;
        if (x != x2 && y != end)
            || ![x, x2, y, end]
                .iter()
                .all(|s| s.parse::<f32>().is_ok_and(f32::is_finite))
        {
            return None;
        }
        let tag = node.document().input_text()[node.range()].strip_suffix("/>")?;
        let paint = &tag[tag.find("stroke=\"")?..];
        Some(Self {
            range: node.range(),
            x,
            y,
            end,
            vertical: x == x2,
            paint,
        })
    }
}

#[test]
fn only_matching_vertical_rules_share_a_pdf_stroke() {
    let line = |x, end, width| {
        format!(
            r##"<line x1="{x}" y1="0" x2="{x}" y2="{end}" stroke="#000" stroke-width="{width}"/>"##
        )
    };
    let horizontal = r##"<line x1="0" y1="0" x2="3" y2="0" stroke="#000" stroke-width="1"/>"##;
    let lines = [
        line(0, 2, 1),
        horizontal.to_string(),
        line(1, 3, 1),
        line(2, 2, 1),
        line(3, 2, 2),
        line(4, 2, 1),
    ]
    .concat();
    for class in [TABLE, RULES, "other"] {
        let svg = format!(r#"<svg><g class="{class}">{lines}</g></svg>"#);
        let result = group_table_rules(&svg).unwrap();
        if class == "other" {
            assert_eq!(result, svg);
            continue;
        }
        assert_eq!(result.matches("<path ").count(), 1);
        assert!(result.contains("M0 0V2M2 0V2"));
        assert!(result.contains(horizontal));
        assert!(result.contains(&line(1, 3, 1)));
        assert!(result.contains(&line(3, 2, 2)));
        assert!(result.contains(&line(4, 2, 1)));
        let transformed = svg.replacen("<line ", "<line transform=\"scale(2)\" ", 1);
        assert_eq!(group_table_rules(&transformed).unwrap(), transformed);
    }
}
