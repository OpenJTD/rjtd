use super::render_support::temporary_output_path;
use crate::input::read_file;
use rjtd_core::ParseLimits;
use rjtd_model::{Document, DocumentTextEdit, JtdFontEdit, parse_document};
use std::fs;
use std::io::Write;
use std::path::Path;

const USAGE: &str = "usage: rjtd save-jtd (--new body.txt | source.jtd --text body.txt | source.jtd --replace unit expected replacement | source.jtd --font unit expected family) -o unused-path.jtd";

fn body(path: &str) -> Result<String, String> {
    let bytes = read_file(path)?;
    let text = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
        .map_err(|_| "expected a UTF-8 text file".to_string())?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

pub(crate) fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    let args: Vec<_> = args.collect();
    let [input @ .., flag, path] = args.as_slice() else {
        return Err(USAGE.into());
    };
    if !matches!(flag.as_str(), "-o" | "--output") {
        return Err(USAGE.into());
    }
    let output = Path::new(path);
    let limit = ParseLimits::DEFAULT.max_input_bytes();
    let (ext, result) = match input {
        [option, file] if option == "--new" => {
            ("jtd", Document::create_plain_jtd(&body(file)?, limit))
        }
        [source, options @ ..] if !source.starts_with("--") => {
            let ext = Path::new(source)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if !["jtd", "jtt", "jttc"]
                .iter()
                .any(|x| x.eq_ignore_ascii_case(ext))
            {
                return Err("expected .jtd, .jtt or .jttc source".into());
            }
            let doc = parse_document(&read_file(source)?).map_err(|e| e.to_string())?;
            let saved = match options {
                [flag, file] if flag == "--text" => doc.save_jtd_with_text(&body(file)?, limit),
                list if !list.is_empty() && list.len() % 4 == 0 => {
                    let mut edits = Vec::new();
                    let mut fonts = Vec::new();
                    for [flag, at, expected, replacement] in list.as_chunks::<4>().0 {
                        if flag != &list[0] || !matches!(flag.as_str(), "--replace" | "--font") {
                            return Err(USAGE.into());
                        }
                        let unit_start = at
                            .parse::<usize>()
                            .map_err(|_| "invalid UTF-16 source position".to_string())?;
                        if flag == "--font" {
                            fonts.push(JtdFontEdit {
                                unit_start,
                                expected,
                                family: replacement,
                            });
                        } else {
                            edits.push(DocumentTextEdit {
                                unit_start,
                                expected,
                                replacement,
                            });
                        }
                    }
                    if fonts.is_empty() {
                        doc.prepare_original_text_edits(&edits, limit)
                    } else {
                        doc.prepare_original_font_edits(&fonts, limit)
                    }
                }
                _ => return Err(USAGE.into()),
            };
            (ext, saved)
        }
        _ => return Err(USAGE.into()),
    };
    if !output
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
    {
        return Err(format!("expected a new .{ext} destination"));
    }
    let bytes = result.map_err(|e| e.to_string())?;
    publish(output, &bytes)?;
    eprintln!(
        "Experimental JTD copy. Check layout and compatibility in Ichitaro before replacing the original."
    );
    Ok(())
}

// Publish a completely written sibling in one step without replacing a file
// that appeared between validation and publication.
fn publish(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = temporary_output_path(path)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temp)
        .map_err(|e| format!("cannot create temporary output: {e}"))?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let published = result.and_then(|_| fs::hard_link(&temp, path));
    let cleanup = fs::remove_file(&temp);
    published.map_err(|e| format!("cannot create new file '{}': {e}", path.display()))?;
    cleanup.map_err(|e| format!("saved, but cannot remove '{}': {e}", temp.display()))
}
