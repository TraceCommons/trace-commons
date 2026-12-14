use std::fs;

use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::daemon::chat::tools::diff::{EditError, apply_edits};
use crate::daemon::chat::tools::folders::ChatToolFolder;

fn make_folder(path: &Path) -> ChatToolFolder {
    ChatToolFolder {
        id: Uuid::new_v4(),
        display_name: "workspace".to_string(),
        path: path.to_path_buf(),
    }
}

#[test]
fn path_checks_refuse_escape_and_windows_names() {
    let rejected = [
        "../x",
        "a/../../x",
        "/etc/passwd",
        r"C:\x",
        r"\\?\C:\x",
        r"\\.\pipe\x",
        "a:b",
        "CON",
        "con.txt",
        "COM\u{00B9}",
        "LPT\u{00B2}.log",
        "name.",
        "name ",
        "a\0b",
        "",
    ];
    for p in rejected {
        assert!(
            check_relative_path(p).is_err(),
            "expected `{p:?}` to be rejected"
        );
    }

    let accepted = ["a/b.txt", ".hidden", "dir-evil/x", "src/main.rs"];
    for p in accepted {
        assert!(
            check_relative_path(p).is_ok(),
            "expected `{p:?}` to be accepted"
        );
    }
}

#[test]
fn prefix_sibling_is_not_inside() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("dir");
    let evil = base.path().join("dir-evil");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&evil).unwrap();
    fs::write(evil.join("secret"), "top-secret").unwrap();

    let folder = make_folder(&dir);
    let err = run(
        &folder,
        "read_file",
        &json!({ "path": "../dir-evil/secret" }),
        None,
    )
    .unwrap_err();
    assert!(matches!(err, FileToolError::InvalidPath { .. }));
    assert!(!err.to_tool_message().contains(&evil.display().to_string()));
}

#[cfg(unix)]
#[test]
fn symlinks_leaving_the_folder_are_refused_and_inside_ones_work() {
    use std::os::unix::fs::symlink;

    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("workspace");
    let outside = base.path().join("outside");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "OUTSIDE-SECRET").unwrap();
    fs::write(dir.join("inside.txt"), "INSIDE-OK").unwrap();

    symlink(outside.join("secret.txt"), dir.join("escape_file.txt")).unwrap();
    symlink(&outside, dir.join("escape_dir")).unwrap();
    symlink("inside.txt", dir.join("inside_link.txt")).unwrap();
    symlink("sub", dir.join("sub_link")).unwrap();
    fs::write(dir.join("sub/nested.txt"), "nested").unwrap();

    let folder = make_folder(&dir);

    // Outside symlink refused for read, write, list.
    assert!(
        run(
            &folder,
            "read_file",
            &json!({ "path": "escape_file.txt" }),
            None
        )
        .is_err()
    );
    assert!(
        run(
            &folder,
            "write_file",
            &json!({ "path": "escape_file.txt", "content": "x" }),
            None
        )
        .is_err()
    );
    assert!(
        run(
            &folder,
            "list_directory",
            &json!({ "path": "escape_dir" }),
            None
        )
        .is_err()
    );

    // Inside symlink reads cleanly.
    let inside = run(
        &folder,
        "read_file",
        &json!({ "path": "inside_link.txt" }),
        None,
    )
    .unwrap();
    assert!(inside.contains("INSIDE-OK"));

    // search_files does not descend symlinked dirs (neither outside nor inside).
    let search = run(
        &folder,
        "search_files",
        &json!({ "path": ".", "pattern": "*.txt" }),
        None,
    )
    .unwrap();
    assert!(!search.contains("secret.txt"));
    assert!(!search.contains("sub_link/nested.txt"));
    assert!(search.contains("sub/nested.txt"));
}

#[cfg(unix)]
#[test]
fn symlink_swap_race_never_reads_outside() {
    use std::os::unix::fs::symlink;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("workspace");
    let outside = base.path().join("outside");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let marker = "OUTSIDE-MARKER-998877";
    let outside_file = outside.join("secret.txt");
    let inside_file = dir.join("inside.txt");
    fs::write(&outside_file, marker).unwrap();
    fs::write(&inside_file, "safe-inside").unwrap();

    let link = dir.join("link.txt");
    symlink(&inside_file, &link).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let link_bg = link.clone();
    let inside_bg = inside_file.clone();
    let outside_bg = outside_file.clone();

    let flipper = std::thread::spawn(move || {
        let mut i = 0usize;
        while !stop_bg.load(Ordering::Relaxed) && i < 2000 {
            let tmp = link_bg.with_extension(format!("swap-{i}"));
            let target = if i.is_multiple_of(2) {
                &outside_bg
            } else {
                &inside_bg
            };
            let _ = symlink(target, &tmp);
            let _ = fs::rename(&tmp, &link_bg);
            i += 1;
        }
    });

    let folder = make_folder(&dir);
    for _ in 0..2000 {
        if let Ok(body) = run(&folder, "read_file", &json!({ "path": "link.txt" }), None) {
            assert!(
                !body.contains(marker),
                "symlink race leaked outside file content"
            );
        }
    }
    stop.store(true, Ordering::Relaxed);
    flipper.join().unwrap();
}

#[test]
fn write_is_atomic_and_create_is_exclusive() {
    let dir = tempfile::tempdir().unwrap();
    let folder = make_folder(dir.path());
    fs::write(dir.path().join("notes.txt"), "v1\n").unwrap();

    // Replace existing file atomically; no `.tc-tmp-` left behind.
    let prev = preview(
        &folder,
        "write_file",
        &json!({ "path": "notes.txt", "content": "v2\n" }),
    )
    .unwrap();
    assert!(matches!(prev.kind, PreviewKind::Diff { .. }));
    run(
        &folder,
        "write_file",
        &json!({ "path": "notes.txt", "content": "v2\n" }),
        Some(&prev),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "v2\n"
    );
    for entry in fs::read_dir(dir.path()).unwrap().flatten() {
        assert!(!entry.file_name().to_string_lossy().contains(".tc-tmp-"));
    }

    // Creating a new file with NewFile preview fails if file appeared meanwhile.
    let new_prev = preview(
        &folder,
        "write_file",
        &json!({ "path": "fresh.txt", "content": "hello\n" }),
    )
    .unwrap();
    assert!(matches!(new_prev.kind, PreviewKind::NewFile { .. }));
    fs::write(dir.path().join("fresh.txt"), "raced\n").unwrap();
    let err = run(
        &folder,
        "write_file",
        &json!({ "path": "fresh.txt", "content": "hello\n" }),
        Some(&new_prev),
    )
    .unwrap_err();
    assert!(matches!(err, FileToolError::AlreadyExists { .. }));

    // Base hash mismatch between preview and run refuses with ChangedSincePreview.
    let edit_prev = preview(
        &folder,
        "edit_file",
        &json!({
            "path": "notes.txt",
            "edits": [{ "old_text": "v2", "new_text": "v3" }]
        }),
    )
    .unwrap();
    fs::write(dir.path().join("notes.txt"), "external-change\n").unwrap();
    let err = run(
        &folder,
        "edit_file",
        &json!({
            "path": "notes.txt",
            "edits": [{ "old_text": "v2", "new_text": "v3" }]
        }),
        Some(&edit_prev),
    )
    .unwrap_err();
    assert!(matches!(err, FileToolError::ChangedSincePreview { .. }));
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "external-change\n"
    );
}

#[test]
fn edit_matching_passes_and_hints() {
    // 1. CRLF file edited with LF old_text keeps CRLF on every line.
    let crlf_in = "line1\r\nline2\r\nline3\r\n";
    let crlf_out = apply_edits(crlf_in, &[("line1\nline2".into(), "A\nB".into())]).unwrap();
    assert_eq!(crlf_out, "A\r\nB\r\nline3\r\n");

    // 2. Curly-quote old_text matches straight-quote file.
    let straight = "let msg = \"hello\";\n";
    let curly_out = apply_edits(
        straight,
        &[(
            "let msg = \u{201C}hello\u{201D};".into(),
            "let msg = \"world\";".into(),
        )],
    )
    .unwrap();
    assert_eq!(curly_out, "let msg = \"world\";\n");

    // 3. Trailing spaces in file do not block a match.
    let trailing = "fn foo() {   \n    bar();  \n}\n";
    let trimmed_out = apply_edits(
        trailing,
        &[(
            "fn foo() {\n    bar();\n}".into(),
            "fn foo() {\n    baz();\n}".into(),
        )],
    )
    .unwrap();
    assert_eq!(trimmed_out, "fn foo() {\n    baz();\n}\n");

    // 4. Ambiguous match errors with count.
    let dup = "alpha\nbeta\nalpha\n";
    assert_eq!(
        apply_edits(dup, &[("alpha".into(), "gamma".into())]),
        Err(EditError::Ambiguous { count: 2 })
    );

    // 5. Already-applied hint when new_text (>= 20 non-space chars) is present.
    let already = "fn already_implemented_function_here() -> bool { true }\n";
    let err = apply_edits(
        already,
        &[(
            "fn missing_old_function_name() -> bool { false }".into(),
            "fn already_implemented_function_here() -> bool { true }".into(),
        )],
    )
    .unwrap_err();
    match err {
        EditError::NotFound { hint: Some(h) } => assert!(h.contains("already in the file")),
        other => panic!("unexpected {other:?}"),
    }

    // 6. Closest matching lines hint when one line differs.
    let file_body = "fn alpha() {\n    let x = 1;\n    let y = 999;\n    let z = 3;\n}\n";
    let err = apply_edits(
        file_body,
        &[(
            "fn alpha() {\n    let x = 1;\n    let y = 2;\n    let z = 3;\n}".into(),
            "fn alpha() {}".into(),
        )],
    )
    .unwrap_err();
    match err {
        EditError::NotFound { hint: Some(h) } => {
            assert!(h.contains("1: fn alpha() {"));
            assert!(h.lines().count() <= 13);
        }
        other => panic!("unexpected {other:?}"),
    }

    // 7. Miss sharing no lines gives no hint.
    let err = apply_edits(
        "completely unrelated content\n",
        &[("something else entirely".into(), "short".into())],
    )
    .unwrap_err();
    assert_eq!(err, EditError::NotFound { hint: None });
}

#[test]
fn read_pages_with_next() {
    let dir = tempfile::tempdir().unwrap();
    let folder = make_folder(dir.path());

    // 2500-line file pages at 2000 lines.
    let many: String = (1..=2500).map(|i| format!("row-{i}\n")).collect();
    fs::write(dir.path().join("many.txt"), &many).unwrap();

    let page1 = run(&folder, "read_file", &json!({ "path": "many.txt" }), None).unwrap();
    assert!(page1.starts_with("1: row-1\n"));
    assert!(page1.ends_with("[next: offset 2001]"));

    let page2 = run(
        &folder,
        "read_file",
        &json!({ "path": "many.txt", "offset": 2001 }),
        None,
    )
    .unwrap();
    assert!(page2.starts_with("2001: row-2001\n"));
    assert!(!page2.contains("[next:"));

    // 10 lines of 10 KiB stops before 64 KiB on a line boundary with next.
    let wide_line = "x".repeat(10 * 1024);
    let wide: String = (0..10).map(|_| format!("{wide_line}\n")).collect();
    fs::write(dir.path().join("wide.txt"), &wide).unwrap();
    let wide_p1 = run(&folder, "read_file", &json!({ "path": "wide.txt" }), None).unwrap();
    assert!(wide_p1.len() <= MAX_RESULT_BYTES);
    assert!(wide_p1.contains("[next: offset "));
}

#[test]
fn refuses_binary_and_oversized_reads() {
    let dir = tempfile::tempdir().unwrap();
    let folder = make_folder(dir.path());

    fs::write(dir.path().join("has_nul.bin"), b"abc\0def").unwrap();
    assert!(matches!(
        run(
            &folder,
            "read_file",
            &json!({ "path": "has_nul.bin" }),
            None
        ),
        Err(FileToolError::BinaryOrNonUtf8 { .. })
    ));

    fs::write(dir.path().join("badutf8.bin"), [0xff, 0xfe, 0xfd]).unwrap();
    assert!(matches!(
        run(
            &folder,
            "read_file",
            &json!({ "path": "badutf8.bin" }),
            None
        ),
        Err(FileToolError::BinaryOrNonUtf8 { .. })
    ));

    let oversized = vec![b'a'; (MAX_FILE_READ_BYTES + 1) as usize];
    fs::write(dir.path().join("huge.txt"), oversized).unwrap();
    assert!(matches!(
        run(&folder, "read_file", &json!({ "path": "huge.txt" }), None),
        Err(FileToolError::FileTooLarge { .. })
    ));
}

/// Replacing a file keeps its mode: a 0600 secrets file must not become
/// world-readable, and a 0755 script must keep its execute bit.
#[cfg(unix)]
#[test]
fn replacing_a_file_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let folder = make_folder(dir.path());
    for (name, mode, tool, args) in [
        (
            ".env",
            0o600,
            "edit_file",
            json!({ "path": ".env", "edits": [{ "old_text": "v1", "new_text": "v2" }] }),
        ),
        (
            "deploy.sh",
            0o755,
            "write_file",
            json!({ "path": "deploy.sh", "content": "v2\n" }),
        ),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, "v1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        let prev = preview(&folder, tool, &args).unwrap();
        run(&folder, tool, &args, Some(&prev)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "v2\n", "{name}");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
            mode,
            "{name}"
        );
    }
}
