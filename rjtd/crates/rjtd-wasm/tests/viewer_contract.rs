use std::path::PathBuf;

fn viewer_html() -> Option<String> {
    let project_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if project_root.join("rjtd/Cargo.toml").is_file() {
        return Some(
            std::fs::read_to_string(project_root.join("openjtd.github.io/index.html"))
                .expect("repository viewer must be readable"),
        );
    }
    None
}

#[test]
fn viewer_discards_stale_reads_and_resets_the_file_picker() {
    let Some(html) = viewer_html() else { return };
    let (open, rest) = html
        .split_once("async function openFile(file)")
        .unwrap()
        .1
        .split_once("function resetViewer(")
        .unwrap();
    let reset = rest.split_once("function closeViewer(").unwrap().0;
    let read = open
        .find("await Promise.all([file.arrayBuffer(), loadWasm()])")
        .unwrap();
    let guard = open
        .find("if (request !== openGeneration) return;")
        .unwrap();
    assert!(open[..read].contains("const request = ++openGeneration;"));
    assert!(open[..read].contains("try {"));
    assert!(read < guard && guard < open.find("doc.free()").unwrap());
    assert!(open.contains("if (request === openGeneration) resetViewer("));
    assert!(reset.contains("++openGeneration;"));
    assert!(reset.contains("fileInput.value = '';"));
}

#[test]
fn viewer_shares_wasm_initialization_and_retries_on_the_next_selection() {
    let Some(html) = viewer_html() else { return };
    let loader = html
        .split_once("function loadWasm()")
        .unwrap()
        .1
        .split_once("function setStatus(")
        .unwrap()
        .0;
    assert!(loader.contains("wasmReady ??="));
    assert!(loader.contains("wasmReady = null;"));
    assert!(loader.contains("throw error;"));
    assert!(html.contains("loadWasm().catch("));
    assert!(html.contains("if (openGeneration === 0) setStatus("));
}

#[test]
fn viewer_sets_file_name_before_reading_page_count() {
    let Some(viewer_html) = viewer_html() else {
        return;
    };
    let constructor_offset = viewer_html
        .find("doc = new JtdDocument(bytes);")
        .expect("viewer must construct the WASM document from the selected file");
    let after_constructor = &viewer_html[constructor_offset..];
    let file_name_offset = after_constructor
        .find("doc.setFileName(file.name);")
        .expect("viewer must pass the selected file name to the WASM document");
    let page_count_offset = after_constructor
        .find("totalPages = doc.pageCount();")
        .expect("viewer must read the document page count");

    assert!(
        file_name_offset < page_count_offset,
        "viewer must apply filename-backed source hints before rendering pages"
    );
}

#[test]
fn viewer_exposes_open_errors_in_the_visible_drop_zone() {
    let Some(viewer_html) = viewer_html() else {
        return;
    };
    assert!(
        viewer_html.contains("id=\"drop-error\"")
            && viewer_html.contains("class=\"drop-zone__error\"")
            && viewer_html.contains("role=\"alert\""),
        "viewer must provide an accessible error surface beside the file picker"
    );
    assert!(
        viewer_html.contains(
            "document.getElementById('drop-error').textContent = msg.startsWith('エラー:') ? msg : '';"
        ),
        "file-open failures must remain visible while the viewer itself is hidden"
    );
    assert!(
        viewer_html.contains("resetViewer(`エラー: ${e}`);")
            && viewer_html.contains("function resetViewer(status = '')")
            && viewer_html.contains("document.getElementById('drop-zone').style.display = 'flex';"),
        "failed replacement uploads must return to the drop zone before exposing the error"
    );
}

#[test]
fn viewer_uses_the_canonical_entry_point_with_the_legacy_constructor_alias() {
    let Some(viewer) = viewer_html() else {
        return;
    };
    assert!(viewer.contains("import init, { JtdDocument } from './rjtd.mjs';"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let entry = std::fs::read_to_string(root.join("openjtd.github.io/rjtd.mjs")).unwrap();
    assert!(entry.contains("HwpDocument as JtdDocument"));
    assert!(entry.contains("HwpDocument,"));
}
