use super::support::write_named_sample;
use std::fs;
use std::process::Command;

#[test]
fn save_jtd_creates_and_resizes_copies_without_overwriting_existing_paths() {
    let body = write_named_sample("body.txt", "\u{feff}東京😀\r\n서울".as_bytes().to_vec());
    let dir = body.parent().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rjtd"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(
        run(&["save-jtd", "--new", "body.txt", "-o", "input.jtd"])
            .status
            .success()
    );
    let original = fs::read(dir.join("input.jtd")).unwrap();
    assert_eq!(run(&["cat", "input.jtd"]).stdout, "東京😀\n서울".as_bytes());
    assert!(
        run(&[
            "save-jtd",
            "input.jtd",
            "--replace",
            "16",
            "東京",
            "東京と京都",
            "--replace",
            "18",
            "😀",
            "",
            "-o",
            "copy.jtd"
        ])
        .status
        .success()
    );
    assert_eq!(
        run(&["cat", "copy.jtd"]).stdout,
        "東京と京都\n서울".as_bytes()
    );
    fs::write(&body, "あ\n\nい").unwrap();
    assert!(
        run(&[
            "save-jtd",
            "copy.jtd",
            "--text",
            "body.txt",
            "-o",
            "saved.jtd"
        ])
        .status
        .success()
    );
    assert_eq!(run(&["cat", "saved.jtd"]).stdout, "あ\n\nい".as_bytes());
    assert!(
        run(&[
            "save-jtd",
            "input.jtd",
            "--font",
            "16",
            "東京",
            "Hiragino Sans",
            "--font",
            "21",
            "서울",
            "Apple SD Gothic Neo",
            "-o",
            "family.jtd"
        ])
        .status
        .success()
    );
    let with_fonts = fs::read(dir.join("family.jtd")).unwrap();
    let doc = rjtd_model::parse_document(&with_fonts).unwrap();
    assert_eq!(
        doc.fonts().iter().map(|f| f.name()).collect::<Vec<_>>(),
        ["Hiragino Sans", "Apple SD Gothic Neo"]
    );
    assert_eq!(
        run(&["cat", "family.jtd"]).stdout,
        "東京😀\n서울".as_bytes()
    );
    for options in [
        vec![
            "input.jtd",
            "--font",
            "16",
            "stale",
            "Body Face",
            "-o",
            "bad.jtd",
        ],
        vec![
            "input.jtd",
            "--font",
            "16",
            "東京",
            "Body Face",
            "--replace",
            "21",
            "서울",
            "Seoul",
            "-o",
            "bad.jtd",
        ],
        vec!["input.jtd", "--text", "body.txt", "-o", "input.jtd"],
        vec!["input.jtd", "--text", "body.txt", "-o", "copy.jtd"],
        vec![
            "input.jtd",
            "--replace",
            "18",
            "abc",
            "abc1",
            "-o",
            "bad.jtd",
        ],
        vec!["input.jtd", "--replace", "19", "", "x", "-o", "bad.jtd"],
        vec!["--new", "body.txt", "-o", "bad.odt"],
    ] {
        let mut args = vec!["save-jtd"];
        args.extend(options);
        assert!(!run(&args).status.success());
    }
    assert_eq!(fs::read(dir.join("input.jtd")).unwrap(), original);
    assert_eq!(
        run(&["cat", "copy.jtd"]).stdout,
        "東京と京都\n서울".as_bytes()
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 5);
    fs::remove_dir_all(dir).unwrap();
}
