//! The `logica` binary on files and command lines that are wrong: every subcommand on missing,
//! empty, truncated and corrupted input of each format, bad output paths and a closed pipe. The
//! rule for all of them: no panic, exit code 1 (or 2 for a wrong command line), the reason on
//! stderr in one plain sentence, and nothing on stdout.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_logica");

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(rel)
}

fn logica(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env("LOGICA_USB", "0")
        .stdin(Stdio::null())
        .output()
        .expect("the logica binary starts")
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("logica-cli-hard-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.path(name);
        std::fs::write(&p, bytes).unwrap();
        p.display().to_string()
    }
    fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The rules every failure obeys.
fn assert_failed(what: &str, o: &Output, code: i32) {
    let (out, err) = (text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(code), "{what}: exit code; stderr: {err}");
    assert!(out.is_empty(), "{what}: stdout must stay empty, was: {out}");
    assert!(!err.contains("panicked") && !err.contains("RUST_BACKTRACE"), "{what}: panic: {err}");
    let first = err.lines().next().unwrap_or("");
    let message = first.strip_prefix("logica: ").unwrap_or_else(|| panic!("{what}: stderr: {err}"));
    assert!(message.ends_with('.'), "{what}: a sentence ends with a period: {message}");
    assert!(message.len() > 25, "{what}: says too little: {message}");
}

/// Either it worked (exit 0, nothing on stderr unless a warning) or it failed by the rules.
fn assert_ok_or_failed(what: &str, o: &Output) {
    match o.status.code() {
        Some(0) => {}
        _ => assert_failed(what, o, 1),
    }
}

fn commands(file: &str, out: &str) -> Vec<(String, Vec<String>)> {
    let f = file.to_string();
    vec![
        ("inspect".into(), vec!["inspect".into(), f.clone()]),
        ("inspect --json".into(), vec!["inspect".into(), "--json".into(), f.clone()]),
        ("inspect --index".into(), vec!["inspect".into(), "--index".into(), f.clone()]),
        ("convert".into(), vec!["convert".into(), f, out.into()]),
    ]
}

fn run_all(file: &str, out_dir: &Scratch) -> Vec<(String, Output)> {
    commands(file, &out_dir.path("out.lacap").display().to_string())
        .into_iter()
        .map(|(name, args)| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            (name, logica(&args))
        })
        .collect()
}

#[test]
fn missing_files_and_directories_fail_the_same_way_everywhere() {
    let s = Scratch::new("missing");
    let missing = s.path("missing.sr").display().to_string();
    let dir = s.path("folder.sr");
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.display().to_string();
    for (label, file, why) in
        [("missing", &missing, "could not be opened"), ("directory", &dir, "is a folder")]
    {
        for (name, o) in run_all(file, &s) {
            let what = format!("{label}: {name}");
            assert_failed(&what, &o, 1);
            let err = text(&o.stderr);
            assert!(err.contains(why), "{what}: {err}");
        }
        assert!(!s.path("out.lacap").exists(), "{label}: convert left an output");
    }
}

#[test]
fn empty_files_fail_by_the_rules_in_every_format() {
    let s = Scratch::new("empty");
    for ext in ["lacap", "sr", "vcd", "demo"] {
        let file = s.write(&format!("empty.{ext}"), b"");
        for (name, o) in run_all(&file, &s) {
            assert_failed(&format!("empty .{ext}: {name}"), &o, 1);
        }
        assert_eq!(s.names().iter().filter(|n| n.starts_with("out")).count(), 0);
    }
}

/// Every supported format, from a committed fixture; the `.lacap` is made by `convert`.
fn originals(s: &Scratch) -> Vec<(&'static str, Vec<u8>)> {
    let lacap = s.path("original.lacap");
    let o = logica(&[
        "convert",
        &fixture("formats/sr/mixed-8ch-1mhz.sr").display().to_string(),
        &lacap.display().to_string(),
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    vec![
        ("lacap", std::fs::read(&lacap).unwrap()),
        ("sr", std::fs::read(fixture("formats/sr/mixed-8ch-1mhz.sr")).unwrap()),
        ("vcd", std::fs::read(fixture("formats/vcd/features.vcd")).unwrap()),
        ("demo", std::fs::read(fixture("captures/mystery_B.demo")).unwrap()),
    ]
}

#[test]
fn truncated_and_corrupted_files_never_panic_and_never_write_output() {
    let s = Scratch::new("damaged");
    for (ext, bytes) in originals(&s) {
        let mut variants: Vec<(String, Vec<u8>)> = Vec::new();
        for cut in [1, 4, 16, bytes.len() / 3, bytes.len() / 2, bytes.len() - 1] {
            variants.push((format!("truncated to {cut}"), bytes[..cut].to_vec()));
        }
        // the start, the middle and the end overwritten
        for at in [0, bytes.len() / 2, bytes.len().saturating_sub(24)] {
            let mut b = bytes.clone();
            let end = (at + 16).min(b.len());
            b[at..end].fill(0xFF);
            variants.push((format!("corrupted at {at}"), b));
        }
        // garbage of the same length
        variants.push((
            "noise".into(),
            (0..bytes.len()).map(|i| u8::try_from(i * 7919 % 251).unwrap()).collect(),
        ));
        for (label, data) in variants {
            let file = s.write(&format!("damaged.{ext}"), &data);
            for (name, o) in run_all(&file, &s) {
                let what = format!(".{ext} {label}: {name}");
                assert_ok_or_failed(&what, &o);
                if o.status.code() != Some(0) {
                    assert!(!s.path("out.lacap").exists(), "{what}: a failed convert left its output");
                }
                let _ = std::fs::remove_file(s.path("out.lacap"));
                let left: Vec<String> = s.names().into_iter().filter(|n| n.contains("partial")).collect();
                assert!(left.is_empty(), "{what}: working file left: {left:?}");
            }
        }
    }
    // a start that is not the format's own is always refused
    for ext in ["lacap", "sr", "vcd", "demo"] {
        let file = s.write(&format!("noise.{ext}"), &[0xFF; 64]);
        for (name, o) in run_all(&file, &s) {
            assert_failed(&format!("noise .{ext}: {name}"), &o, 1);
        }
    }
}

#[test]
fn an_unsupported_extension_is_refused_with_the_supported_ones() {
    let s = Scratch::new("extension");
    for name in ["notes.txt", "capture", "capture.csv"] {
        let file = s.write(name, b"1,0,1\n");
        for (what, o) in run_all(&file, &s) {
            assert_failed(&format!("{name}: {what}"), &o, 1);
            let err = text(&o.stderr);
            if what != "inspect --index" {
                assert!(err.contains("is not a capture format this version reads"), "{name}: {err}");
            }
        }
    }
    assert!(!s.path("out.lacap").exists());
}

#[test]
fn convert_to_a_bad_output_path_fails_and_leaves_nothing_behind() {
    let s = Scratch::new("output");
    let input = fixture("formats/vcd/features.vcd").display().to_string();

    // an existing output is kept without --force
    let existing = s.write("there.lacap", b"keep me");
    let o = logica(&["convert", &input, &existing]);
    assert_failed("existing output", &o, 1);
    assert!(text(&o.stderr).contains("already exists; add --force to replace it"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");

    // a folder is not replaced, with or without --force
    let folder = s.path("folder.lacap");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.display().to_string();
    for flags in [&["convert", &input, &folder][..], &["convert", "--force", &input, &folder][..]] {
        assert_failed("output is a folder", &logica(flags), 1);
        assert!(Path::new(&folder).is_dir());
    }

    // a folder that is not there
    let nowhere = s.path("no/such/dir/out.lacap").display().to_string();
    assert_failed("output folder missing", &logica(&["convert", &input, &nowhere]), 1);

    // not a .lacap name, and the input as the output
    assert_failed(
        "output extension",
        &logica(&["convert", &input, &s.path("o.vcd").display().to_string()]),
        1,
    );
    assert_failed("same file", &logica(&["convert", "--force", &input, &input]), 1);
    assert_eq!(s.names(), ["folder.lacap", "there.lacap"]);

    // a failed --force keeps the old output whole
    let broken = s.write("broken.vcd", b"$timescale 1ns $end\n");
    let o = logica(&["convert", "--force", &broken, &existing]);
    assert_failed("failed --force", &o, 1);
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
}

#[cfg(unix)]
#[test]
fn convert_to_an_unwritable_folder_fails_without_a_partial_file() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("readonly");
    let locked = s.path("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(locked.join("probe"), b"").is_ok() {
        return; // running as root: permissions do not stop us
    }
    let input = fixture("formats/vcd/features.vcd").display().to_string();
    let out = locked.join("out.lacap").display().to_string();
    let o = logica(&["convert", &input, &out]);
    assert_failed("unwritable folder", &o, 1);
    assert_eq!(std::fs::read_dir(&locked).unwrap().count(), 0);

    // an existing output that cannot be replaced stays as it was
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&out, b"keep me").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    let o = logica(&["convert", "--force", &input, &out]);
    assert_failed("unwritable replace", &o, 1);
    assert_eq!(std::fs::read(&out).unwrap(), b"keep me");
    assert_eq!(std::fs::read_dir(&locked).unwrap().count(), 1);
}

#[test]
fn wrong_command_lines_exit_2_with_the_reason_on_stderr() {
    let s = Scratch::new("usage");
    let f = s.write("a.vcd", b"");
    for args in [
        vec!["inspect"],
        vec!["inspect", "--bogus", &f],
        vec!["inspect", "--json", "--index", &f],
        vec!["inspect", &f, &f],
        vec!["convert"],
        vec!["convert", &f],
        vec!["convert", "--bogus", &f, "x.lacap"],
        vec!["convert", &f, "x.lacap", "y.lacap"],
        vec!["open"],
        vec!["open", "--bogus", &f],
        vec!["open", &f, &f],
        vec!["mcp", "--bogus"],
        vec!["mcp", "some-file"],
        vec!["bogus"],
        vec!["--bogus"],
    ] {
        let o = logica(&args);
        assert_failed(&args.join(" "), &o, 2);
        assert!(text(&o.stderr).contains("logica help"), "{args:?}");
    }
    assert!(!Path::new("x.lacap").exists());
}

#[test]
fn open_with_a_missing_file_fails_before_it_starts_anything() {
    let s = Scratch::new("open");
    let o = logica(&["open", &s.path("missing.lacap").display().to_string()]);
    assert_failed("open missing", &o, 1);
    assert!(text(&o.stderr).contains("could not be opened"));
    // without an app on this machine
    let f = s.write("a.lacap", b"x");
    let o = Command::new(BIN)
        .args(["open", &f])
        .env("LOGICA_USB", "0")
        .env("LOGICA_DATA_DIR", s.path("data"))
        .output()
        .unwrap();
    assert_failed("open without an app", &o, 1);
    assert!(text(&o.stderr).contains("has not run on this machine"));
}

#[test]
fn a_closed_pipe_ends_the_command_quietly() {
    let big = fixture("captures/mystery_D.demo").display().to_string();
    for args in [vec!["inspect", &big], vec!["inspect", "--json", &big], vec!["help"], vec!["version"]] {
        let mut child = Command::new(BIN)
            .args(&args)
            .env("LOGICA_USB", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take()); // the reader has gone
        let o = child.wait_with_output().unwrap();
        let err = text(&o.stderr);
        assert!(!err.contains("panicked"), "{args:?}: {err}");
        assert!(!err.contains("Broken pipe") || err.starts_with("logica: "), "{args:?}: {err}");
        assert!(matches!(o.status.code(), Some(0 | 1)), "{args:?}: {:?}", o.status);
    }
}

#[cfg(unix)]
#[test]
fn inspect_piped_into_head_does_not_panic() {
    let big = fixture("captures/mystery_D.demo").display().to_string();
    let o = Command::new("sh")
        .arg("-c")
        .arg(format!("\"{BIN}\" inspect --json '{big}' | head -1; echo \"${{PIPESTATUS:-}}\" >/dev/null"))
        .env("LOGICA_USB", "0")
        .output()
        .unwrap();
    assert_eq!(text(&o.stdout).lines().count(), 1);
    assert!(text(&o.stderr).is_empty(), "{}", text(&o.stderr));
}

#[test]
fn the_help_and_docs_user_cli_name_the_same_options_and_commands() {
    let help = text(&logica(&["help"]).stdout);
    let doc = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/user/cli.md"))
        .unwrap();
    let words = |t: &str, prefix: &str| -> std::collections::BTreeSet<String> {
        t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|w| {
                w.starts_with(prefix) && w[prefix.len()..].starts_with(|c: char| c.is_ascii_alphabetic())
            })
            .map(str::to_string)
            .collect()
    };
    let (h, d) = (words(&help, "--"), words(&doc, "--"));
    assert_eq!(h, d, "options in `logica help` and in docs/user/cli.md");
    for command in ["inspect", "convert", "open", "mcp", "help", "version"] {
        assert!(help.contains(&format!("logica {command}")), "help lacks {command}");
        assert!(doc.contains(&format!("logica {command}")), "docs lack {command}");
    }
    for command in ["inspect", "convert", "open", "mcp"] {
        for flag in ["--help", "-h"] {
            let o = logica(&[command, flag]);
            assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), help.clone()), "{command} {flag}");
        }
    }
    // every option the docs list is accepted by its command
    let f = fixture("formats/vcd/features.vcd").display().to_string();
    for (flag, args) in
        [("--json", vec!["inspect", "--json", &f]), ("--index", vec!["inspect", "--index", "nothing.lacap"])]
    {
        let err = text(&logica(&args).stderr);
        assert!(!err.contains("does not know the option"), "{flag}: {err}");
    }
}
