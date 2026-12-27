use super::*;
use crate::*;
use std::fs;

#[test]
fn recorded_report_prefix_and_reflow_preserve_every_paragraph_when_available() {
    let Ok(files) = fs::read_dir(local_samples_dir()) else {
        return;
    };
    for file in files {
        let path = file.unwrap().path();
        let Some((_, id)) = path
            .file_name()
            .and_then(|f| f.to_str())
            .and_then(|f| f.split_once("-just-finance-"))
        else {
            continue;
        };
        let count = match id {
            "j200003.jtd" | "j200103.jtd" => 10,
            "j200103c.jtd" | "j200203c.jtd" => 18,
            "j200303c.jtd" => 20,
            "j200403sc.jtd" => 15,
            "j200503t.jtd" | "j200203.jtd" | "j200303.jtd" | "j200403.jtd" => 9,
            "j200003c.jtd" | "j200403c.jtd" => 17,
            "j200403s.jtd" | "j200409t.jtd" => 7,
            "j200409c.jtd" => 14,
            "j200503c.jtd" => 19,
            _ => continue,
        };
        let mut core = DocumentCore::from_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(core.page_count(), count, "{id}");
        assert_eq!(
            core.document()
                .metadata()
                .saved_logical_page_count_candidate(),
            Some(count)
        );
        let body = core
            .pages
            .iter()
            .flatten()
            .map(|line| line.text())
            .collect::<String>();
        let original = document_paragraph_texts(core.document())
            .into_iter()
            .map(|(_, s)| s)
            .collect::<String>();
        assert!(body == original, "{id} text order");
        let starts = if id == "j200003c.jtd" {
            9
        } else if id == "j200503t.jtd" {
            4
        } else {
            2
        };
        for (i, page) in core.pages.iter().enumerate() {
            let expected = if i < starts {
                "indexed-report-row-candidate"
            } else {
                "report-row-reflow-candidate"
            };
            assert!(
                page.iter()
                    .all(|l| l.recorded_slot.is_some_and(|s| s.basis() == expected)),
                "{id} {}",
                i + 1
            );
        }
        if id == "j200303c.jtd" {
            assert!(core.has_recorded_boxes());
            let strokes = (1..=count)
                .flat_map(|p| core.recorded_rule_borders(p as usize).unwrap_or_default())
                .collect::<Vec<_>>();
            assert_eq!(strokes.len(), 8647);
            assert_eq!(strokes.iter().filter(|s| s.visible).count(), 6795);
            assert!(strokes.iter().all(|s| !s.reference_backed));
            assert!(
                strokes
                    .iter()
                    .filter(|s| matches!(s.preset, Some(7 | 15)))
                    .all(|s| !s.visible)
            );
            assert!(
                core.get_page_layer_tree(9)
                    .unwrap()
                    .contains("nativeRuleBorderProjection")
            );
            let layer = core.get_page_layer_tree(1).unwrap();
            assert!(layer.contains("recorded-frame-text-candidate"));
            assert!(layer.contains("indexed-report-row-candidate"));
            let svg = core.render_page_svg(1).unwrap();
            assert_eq!(
                layer.matches("recordedFrameConnector").count()
                    + layer.matches("recordedFrameOutline").count(),
                27
            );
            assert_eq!(
                svg.matches("rjtd-recorded-connector").count()
                    + svg.matches("rjtd-recorded-outline").count(),
                27
            );
            assert!(
                !core
                    .render_page_svg(0)
                    .unwrap()
                    .contains("rjtd-title-rounded-frame")
            );
            for (page, paths) in [(0, 1), (2, 0), (9, 4), (10, 4), (11, 4), (12, 0)] {
                assert_eq!(
                    core.render_page_svg(page)
                        .unwrap()
                        .matches("rjtd-recorded-outline")
                        .count(),
                    paths,
                    "page {}",
                    page + 1
                );
            }
            let mut stale = core.document().clone();
            stale.metadata.saved_logical_pages = Some(count - 1);
            assert!(legacy_pages(&stale, WritingMode::Horizontal).is_none());
            let line = core.pages[2]
                .iter()
                .find(|l| l.char_start() > 0 && l.char_end() > l.char_start() + 1)
                .unwrap();
            let p = line.paragraph_index().unwrap();
            let at = line.char_start() + 1;
            let rect = core.cursor_rect_for(p, at).unwrap();
            assert_eq!(rect.page_index, 2);
            assert!(
                core.hit_test(2, rect.x, rect.y)
                    .unwrap()
                    .contains(&format!(r#""paragraphIndex":{p},"charOffset":{at},"#))
            );
            core.insert_text(0, p as u32, at as u32, "X").unwrap();
            assert!(
                core.pages
                    .iter()
                    .flatten()
                    .all(|l| l.recorded_slot.is_none())
            );
        }
    }
}
