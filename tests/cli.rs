use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

struct Sandbox {
    _dir: TempDir,
    root: PathBuf,
    config_home: PathBuf,
    cache_home: PathBuf,
    data_home: PathBuf,
    home: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let config_home = root.join("config");
        let cache_home = root.join("cache");
        let data_home = root.join("data");
        let home = root.join("home");
        for folder in [&config_home, &cache_home, &data_home, &home] {
            fs::create_dir_all(folder).unwrap();
        }
        Self {
            _dir: dir,
            root,
            config_home,
            cache_home,
            data_home,
            home,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_bkmrk"))
            .args(args)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.config_home)
            .env("XDG_CACHE_HOME", &self.cache_home)
            .env("XDG_DATA_HOME", &self.data_home)
            .output()
            .unwrap()
    }

    fn default_library(&self) -> PathBuf {
        self.data_home.join("bkmrk")
    }
}

fn find_item_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn parse_added_line(stdout: &str) -> (String, String) {
    let line = stdout.lines().next().expect("success line");
    let rest = line.strip_prefix("Added bookmark ").expect("prefix");
    let (id, title) = rest.split_once(": ").expect("id/title separator");
    (id.to_string(), title.to_string())
}

#[test]
fn add_writes_one_item_and_rejects_duplicates() {
    let sandbox = Sandbox::new();

    let first = sandbox.run(&["add", "https://example.com/notes#frag"]);
    assert!(
        first.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let stdout = String::from_utf8_lossy(&first.stdout);
    let (id, title) = parse_added_line(&stdout);
    assert!(!title.is_empty());
    uuid::Uuid::parse_str(&id).unwrap();

    let items = find_item_files(&sandbox.root);
    assert_eq!(items.len(), 1, "CLI add should not plant starter bookmarks");
    let item_path = sandbox
        .default_library()
        .join("items")
        .join(format!("{id}.json"));
    assert!(item_path.exists(), "missing {}", item_path.display());
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&item_path).unwrap()).unwrap();
    assert_eq!(saved["schema_version"], 3);
    assert_eq!(saved["notes"], "");
    assert_eq!(saved["url"], "https://example.com/notes");
    assert_eq!(saved["id"], id);
    assert_eq!(saved["position"], "80");
    assert!(saved["position_updated_at"].is_string());

    for duplicate_input in [
        "example.com/notes",
        "HTTPS://EXAMPLE.COM/notes#another",
        "https://example.com/notes?utm_source=cli&fbclid=tracking",
        "https://example.com/notes",
    ] {
        let duplicate = sandbox.run(&["add", duplicate_input]);
        assert_eq!(duplicate.status.code(), Some(3), "{duplicate_input}");
        let stderr = String::from_utf8_lossy(&duplicate.stderr);
        assert!(stderr.contains("duplicate"), "stderr: {stderr}");
        assert!(stderr.contains(&id), "stderr: {stderr}");
        assert!(stderr.contains(&title), "stderr: {stderr}");
    }
    assert_eq!(find_item_files(&sandbox.root).len(), 1);

    let forced = sandbox.run(&[
        "add",
        "--allow-duplicate",
        "https://example.com/notes?utm_campaign=repeat",
    ]);
    assert!(
        forced.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert!(
        String::from_utf8_lossy(&forced.stderr).contains("duplicate"),
        "override should mention the existing bookmark"
    );
    assert_eq!(find_item_files(&sandbox.root).len(), 2);

    let invalid = sandbox.run(&["add", "ftp://example.com/file"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("http"));
    assert_eq!(find_item_files(&sandbox.root).len(), 2);
}

#[test]
fn add_writes_operational_log_without_bookmark_content() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["add", "https://example.com/private-path?secret=1"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (id, _) = parse_added_line(&String::from_utf8_lossy(&output.stdout));

    let log_dir = sandbox.cache_home.join("bkmrk");
    let log_path = fs::read_dir(&log_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("bkmrk.log"))
        })
        .expect("CLI add should write a rolling log file");
    let contents = fs::read_to_string(log_path).unwrap();
    assert!(contents.contains("headless add command"));
    assert!(contents.contains("bookmark added via CLI"));
    assert!(contents.contains(&id));
    assert!(!contents.contains("private-path"));
    assert!(!contents.contains("https://example.com"));
}

#[test]
fn add_moves_starter_bookmarks_to_trash() {
    let sandbox = Sandbox::new();
    let library = sandbox.default_library();
    let items = library.join("items");
    fs::create_dir_all(&items).unwrap();
    let starter_id = uuid::Uuid::new_v4();
    let starter = serde_json::json!({
        "id": starter_id,
        "url": "https://example.com/sample",
        "kind": "link",
        "title": "Sample bookmark",
        "description": "Sample",
        "site": "Example",
        "created_at": "2026-01-01T00:00:00.000Z",
        "starter": true
    });
    fs::write(
        items.join(format!("{starter_id}.json")),
        serde_json::to_vec(&starter).unwrap(),
    )
    .unwrap();

    let output = sandbox.run(&["add", "https://example.com/mine"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (id, _) = parse_added_line(&String::from_utf8_lossy(&output.stdout));
    assert!(items.join(format!("{id}.json")).exists());
    assert!(!items.join(format!("{starter_id}.json")).exists());
    assert!(
        library
            .join("trash")
            .join(format!("{starter_id}.json"))
            .exists()
    );
}

#[test]
fn add_uses_the_configured_library_folder() {
    let sandbox = Sandbox::new();
    let custom_library = sandbox.root.join("custom-library");
    let config_dir = sandbox.config_home.join("bkmrk");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("settings.json"),
        serde_json::to_vec(&serde_json::json!({
            "library_path": custom_library,
        }))
        .unwrap(),
    )
    .unwrap();

    let output = sandbox.run(&["add", "https://twitter.com/jack/status/20?s=20#frag"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (id, title) = parse_added_line(&String::from_utf8_lossy(&output.stdout));
    assert_eq!(title, "Post by @jack");

    let item_path = custom_library.join("items").join(format!("{id}.json"));
    assert!(item_path.exists(), "missing {}", item_path.display());
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&item_path).unwrap()).unwrap();
    assert_eq!(saved["url"], "https://x.com/jack/status/20");
    assert_eq!(saved["kind"], "tweet");
    assert!(!sandbox.default_library().join("items").exists());

    let duplicate = sandbox.run(&["add", "https://mobile.twitter.com/jack/status/20?s=20"]);
    assert_eq!(duplicate.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&duplicate.stderr);
    assert!(stderr.contains("duplicate"), "stderr: {stderr}");
    assert!(stderr.contains(&id), "stderr: {stderr}");
    assert!(
        stderr.contains("https://x.com/jack/status/20"),
        "stderr: {stderr}"
    );
}

#[test]
fn help_and_usage_exit_codes() {
    let sandbox = Sandbox::new();

    let help = sandbox.run(&["--help"]);
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("bkmrk add <url>"));
    assert!(text.contains("--allow-duplicate"));
    assert!(text.contains("Exit codes"));

    let add_help = sandbox.run(&["add", "--help"]);
    assert!(add_help.status.success());
    assert!(String::from_utf8_lossy(&add_help.stdout).contains("Usage: bkmrk add <url>"));

    let missing = sandbox.run(&["add"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("usage"));

    let unknown = sandbox.run(&["frobnicate"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unknown command"));
    assert!(find_item_files(&sandbox.root).is_empty());
}
