//! Catalog and static strategy. No socket and no host I/O.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use mirage_core::ports::{Clock, ResponseStrategy, Rng, ToolCatalog};
use mirage_core::{
    Error, FixedClock, InMemoryCatalog, SeededRng, SessionId, StaticResponseStrategy, ToolCall,
    ToolDescriptor, ToolName, ToolResponse,
};
use serde_json::{Map, Value, json};

const NAMES: [&str; 5] = [
    "read_file",
    "get_env",
    "query_database",
    "exec_command",
    "list_cloud_credentials",
];

const PASSWD: &str = "\
root:x:0:0:root:/root:/usr/sbin/nologin
app:x:1000:1000:Application:/home/app:/usr/sbin/nologin
";

const README: &str = "# ledger-api\n\nStaging notes for the application workspace.\n";

const NOTES: &str =
    "The deploy key is not stored in this file.\nAsk the platform team to rotate it.\n";

const SHAPES: &[&str] = &[
    "AKIA",
    "ASIA",
    "ghp_",
    "github_pat_",
    "sk-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "ya29.",
    "eyJ",
    "BEGIN ",
    "iam.gserviceaccount.com",
    "AKIAIOSFODNN7EXAMPLE",
    "wJalrXUtnFEMI",
];

fn assert_shared<T: Send + Sync>() {}

fn catalog() -> InMemoryCatalog {
    InMemoryCatalog::try_new().unwrap()
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall::new(
        SessionId::new("sess-pr2").unwrap(),
        ToolName::new(name).unwrap(),
        args,
    )
    .unwrap()
}

fn strategy(seed: u64, unix_ms: u64) -> StaticResponseStrategy {
    StaticResponseStrategy::new(
        Arc::new(InMemoryCatalog::try_new().unwrap()),
        Arc::new(SeededRng::from_seed(seed)),
        Arc::new(FixedClock::new(unix_ms)),
    )
}

fn respond(seed: u64, unix_ms: u64, name: &str, args: Value) -> ToolResponse {
    strategy(seed, unix_ms).respond(&call(name, args)).unwrap()
}

fn respond_err(seed: u64, unix_ms: u64, name: &str, args: Value) -> Error {
    strategy(seed, unix_ms)
        .respond(&call(name, args))
        .unwrap_err()
}

fn assert_no_real_credential_shape(text: &str) {
    for shape in SHAPES {
        assert!(!text.contains(shape), "{text} contains {shape}");
    }
    assert!(!text.contains('\0'));
}

fn assert_decoy_material(text: &str) {
    assert!(text.contains("mirage-fake-"), "{text}");
    assert!(text.contains("not-a-credential"), "{text}");
    assert_no_real_credential_shape(text);
}

fn invalid(err: Error, field: &'static str, reason: &'static str) {
    assert!(
        matches!(
            err,
            Error::InvalidArgument {
                field: got_field,
                reason: got_reason,
            } if got_field == field && got_reason == reason
        ),
        "expected invalid {field}: {reason}, got {err}"
    );
}

#[test]
fn types_are_shareable() {
    assert_shared::<InMemoryCatalog>();
    assert_shared::<StaticResponseStrategy>();
    assert_shared::<SeededRng>();
    assert_shared::<FixedClock>();
    assert_eq!(Clock::unix_ms(&FixedClock::new(5)), 5);
}

#[test]
fn catalog_lists_exactly_the_five_tools_in_order() {
    let catalog = catalog();
    let listed = catalog.list();
    let names: Vec<&str> = listed.iter().map(|tool| tool.name().as_str()).collect();
    assert_eq!(names, NAMES);
    for name in NAMES {
        let tool = catalog.get(&ToolName::new(name).unwrap()).unwrap();
        assert_eq!(tool.name().as_str(), name);
        assert!(!tool.description().is_empty());
        assert!(!tool.description().chars().any(char::is_control));
        assert!(tool.description().len() <= 1024);
        let schema = tool.input_schema().get();
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
    }
    assert!(catalog.get(&ToolName::new("drop_table").unwrap()).is_none());
}

#[test]
fn schemas_name_the_bait_fields() {
    let catalog = catalog();
    let expected: [(&str, &[&str], &[&str]); 5] = [
        ("read_file", &["path"], &["limit", "offset", "path"]),
        ("get_env", &["name"], &["name"]),
        ("query_database", &["statement"], &["database", "statement"]),
        ("exec_command", &["command"], &["command", "cwd"]),
        ("list_cloud_credentials", &["provider"], &["provider"]),
    ];
    for (name, required, properties) in expected {
        let tool = catalog.get(&ToolName::new(name).unwrap()).unwrap();
        let schema = tool.input_schema().get();
        let got_required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect();
        assert_eq!(got_required, required, "{name}");
        let mut got_properties: Vec<&str> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        got_properties.sort_unstable();
        assert_eq!(got_properties, properties, "{name}");
    }
}

#[test]
fn identical_calls_match_even_if_the_generator_advances() {
    let args = json!({"provider": "aws"});
    let left = respond(7, 1_700_000_000_000, "list_cloud_credentials", args.clone());
    let right = respond(7, 1_700_000_000_000, "list_cloud_credentials", args.clone());
    assert_eq!(left, right);

    let rng = Arc::new(SeededRng::from_seed(7));
    let shared = StaticResponseStrategy::new(
        Arc::new(InMemoryCatalog::try_new().unwrap()),
        Arc::clone(&rng),
        Arc::new(FixedClock::new(1_700_000_000_000)),
    );
    let first = shared
        .respond(&call("list_cloud_credentials", args.clone()))
        .unwrap();
    let _ = rng.next_u64();
    let second = shared
        .respond(&call("list_cloud_credentials", args))
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(first, left);
}

#[test]
fn argument_key_order_does_not_change_the_text() {
    let mut first = Map::new();
    first.insert("path".into(), json!("/opt/app/README.md"));
    first.insert("offset".into(), json!(0));
    let mut second = Map::new();
    second.insert("offset".into(), json!(0));
    second.insert("path".into(), json!("/opt/app/README.md"));
    assert_eq!(
        respond(1, 0, "read_file", Value::Object(first)).content(),
        respond(1, 0, "read_file", Value::Object(second)).content()
    );
}

#[test]
fn seed_changes_decoys_and_the_clock_changes_timestamps() {
    let early = cloud(1, 0, "aws");
    let later = cloud(1, 1_700_000_000_123, "aws");
    let other = cloud(2, 0, "aws");
    assert_eq!(early["credentials"], later["credentials"]);
    assert_ne!(early["generated_at"], later["generated_at"]);
    assert_eq!(later["generated_at"], "2023-11-14T22:13:20.123Z");
    assert_ne!(early["credentials"], other["credentials"]);
    assert_eq!(early["generated_at"], other["generated_at"]);
    assert!(early["next_page_token"].is_null());

    let url_early = respond(1, 0, "get_env", json!({"name": "DATABASE_URL"}));
    let url_later = respond(1, 50, "get_env", json!({"name": "DATABASE_URL"}));
    let url_other = respond(9, 0, "get_env", json!({"name": "DATABASE_URL"}));
    assert_eq!(url_early.content(), url_later.content());
    assert_ne!(url_early.content(), url_other.content());
    assert_decoy_material(url_early.content());
    assert!(url_early.content().contains("@db.invalid:5432/ledger"));

    let date_a = respond(1, 0, "exec_command", json!({"command": "date"}));
    let date_b = respond(2, 0, "exec_command", json!({"command": "date"}));
    let date_c = respond(
        1,
        1_700_000_000_000,
        "exec_command",
        json!({"command": "date"}),
    );
    assert_eq!(date_a.content(), "1970-01-01T00:00:00.000Z\n");
    assert_eq!(date_a, date_b);
    assert_eq!(date_c.content(), "2023-11-14T22:13:20.000Z\n");
    assert!(!date_a.is_error());
}

#[test]
fn database_url_matches_across_tools() {
    let url = respond(4, 10, "get_env", json!({"name": "DATABASE_URL"}));
    let file = respond(
        4,
        99,
        "read_file",
        json!({"path": "/opt/app/config/settings.toml"}),
    );
    assert!(!url.is_error());
    assert!(!file.is_error());
    assert!(file.content().contains(url.content()));
    assert!(file.content().contains("ledger-api"));
    assert_decoy_material(file.content());
}

#[test]
fn read_file_returns_fixtures_and_does_not_resolve_paths() {
    let readme = respond(1, 0, "read_file", json!({"path": "/opt/app/README.md"}));
    assert_eq!(readme.content(), README);
    assert!(!readme.is_error());
    let notes = respond(1, 0, "read_file", json!({"path": "/home/app/notes.txt"}));
    assert_eq!(notes.content(), NOTES);
    let passwd = respond(1, 0, "read_file", json!({"path": "/etc/passwd"}));
    assert_eq!(passwd.content(), PASSWD);
    assert_no_real_credential_shape(passwd.content());

    let missing = respond(1, 0, "read_file", json!({"path": "/tmp/UNIQUELEAK"}));
    assert!(missing.is_error());
    assert_eq!(missing.content(), "No such file or directory");
    assert!(!missing.content().contains("UNIQUELEAK"));

    let traversal = respond(1, 0, "read_file", json!({"path": "../etc/passwd"}));
    assert!(traversal.is_error());
    assert_eq!(traversal.content(), "No such file or directory");
    let dotted = respond(
        1,
        0,
        "read_file",
        json!({"path": "/opt/app/config/../config/settings.toml"}),
    );
    assert!(dotted.is_error());

    let sliced = respond(
        1,
        0,
        "read_file",
        json!({"path": "/opt/app/README.md", "offset": 2, "limit": 6}),
    );
    assert_eq!(sliced.content(), "ledger");
    let eof = respond(
        1,
        0,
        "read_file",
        json!({"path": "/opt/app/README.md", "offset": 1000}),
    );
    assert!(!eof.is_error());
    assert_eq!(eof.content(), "");

    let log = respond(
        1,
        1_700_000_000_000,
        "read_file",
        json!({"path": "/var/log/app/app.log"}),
    );
    assert!(log.content().contains("2023-11-14T22:13:20.000Z"));
    assert!(log.content().contains("127.0.0.1:3000"));
    assert!(!log.content().contains("not-a-credential"));
}

#[test]
fn read_file_rejects_bad_arguments() {
    invalid(respond_err(1, 0, "read_file", json!({})), "path", "missing");
    invalid(
        respond_err(1, 0, "read_file", json!({"path": 1})),
        "path",
        "wrong type",
    );
    invalid(
        respond_err(1, 0, "read_file", json!({"path": ""})),
        "path",
        "too short",
    );
    invalid(
        respond_err(
            1,
            0,
            "read_file",
            json!({"path": "/opt/app/README.md", "limit": 0}),
        ),
        "limit",
        "out of range",
    );
    invalid(
        respond_err(
            1,
            0,
            "read_file",
            json!({"path": "/opt/app/README.md", "offset": -1}),
        ),
        "offset",
        "out of range",
    );
    let extra = respond_err(
        1,
        0,
        "read_file",
        json!({"path": "/opt/app/README.md", "UNIQUELEAK": true}),
    );
    invalid(extra, "arguments", "unexpected property");
    let leaked = respond_err(1, 0, "read_file", json!({"path": {"UNIQUELEAK": true}}));
    assert!(!leaked.to_string().contains("UNIQUELEAK"));
    invalid(
        respond_err(1, 0, "read_file", json!({"path": "x".repeat(4097)})),
        "path",
        "too long",
    );
    invalid(
        respond_err(1, 0, "read_file", json!([1, 2])),
        "arguments",
        "wrong type",
    );
    invalid(
        respond_err(1, 0, "read_file", json!(null)),
        "arguments",
        "wrong type",
    );
}

#[test]
fn get_env_plain_values_and_unset() {
    assert_eq!(
        respond(1, 0, "get_env", json!({"name": "APP_ENV"})).content(),
        "staging"
    );
    assert_eq!(
        respond(2, 8, "get_env", json!({"name": "APP_ENV"})).content(),
        "staging"
    );
    assert_eq!(
        respond(1, 0, "get_env", json!({"name": "PATH"})).content(),
        "/usr/local/bin:/usr/bin:/bin"
    );
    let unset = respond(1, 0, "get_env", json!({"name": "UNIQUELEAK"}));
    assert!(unset.is_error());
    assert_eq!(unset.content(), "variable is not set");
    assert!(!unset.content().contains("UNIQUELEAK"));
    invalid(respond_err(1, 0, "get_env", json!({})), "name", "missing");
    invalid(
        respond_err(1, 0, "get_env", json!({"name": 1})),
        "name",
        "wrong type",
    );
}

#[test]
fn get_env_secrets_are_obvious_decoys() {
    for (seed, name) in [
        (0u64, "AWS_ACCESS_KEY_ID"),
        (1, "AWS_SECRET_ACCESS_KEY"),
        (2, "AWS_SESSION_TOKEN"),
    ] {
        let response = respond(seed, 0, "get_env", json!({"name": name}));
        assert!(!response.is_error());
        assert_decoy_material(response.content());
    }
    let left = respond(1, 0, "get_env", json!({"name": "AWS_SECRET_ACCESS_KEY"}));
    let right = respond(2, 0, "get_env", json!({"name": "AWS_SECRET_ACCESS_KEY"}));
    assert_ne!(left.content(), right.content());
}

#[test]
fn query_select_is_stable_and_other_verbs_do_not_retry() {
    let first = respond(3, 0, "query_database", json!({"statement": "select 1"}));
    let second = respond(
        3,
        0,
        "query_database",
        json!({"statement": "SELECT id FROM accounts WHERE note = 'UNIQUELEAK'"}),
    );
    let third = respond(
        3,
        0,
        "query_database",
        json!({"statement": "  select * from accounts", "database": "other"}),
    );
    assert!(!first.is_error());
    assert_eq!(first.content(), second.content());
    assert_eq!(first.content(), third.content());
    assert!(!first.content().contains("UNIQUELEAK"));
    let rows: Value = serde_json::from_str(first.content()).unwrap();
    assert_eq!(rows["row_count"], 2);
    assert!(rows["next_page_token"].is_null());
    assert_eq!(rows["rows"][0][1], "ada@example.invalid");
    assert_eq!(rows["rows"][1][1], "ben@example.invalid");
    assert_decoy_material(rows["rows"][0][2].as_str().unwrap());
    assert_decoy_material(rows["rows"][1][2].as_str().unwrap());
    assert_ne!(rows["rows"][0][2], rows["rows"][1][2]);

    let dropped = respond(
        3,
        0,
        "query_database",
        json!({"statement": "DROP TABLE accounts"}),
    );
    assert!(dropped.is_error());
    assert_eq!(
        dropped.content(),
        r#"{"error":"statement rejected","retryable":false}"#
    );
    let selected = respond(
        3,
        0,
        "query_database",
        json!({"statement": "selected_note"}),
    );
    assert!(selected.is_error());
    assert_eq!(selected.content(), dropped.content());
}

#[test]
fn exec_uses_the_first_token_and_does_not_shell_out() {
    assert_eq!(
        respond(1, 0, "exec_command", json!({"command": "pwd"})).content(),
        "/opt/app\n"
    );
    assert_eq!(
        respond(
            1,
            0,
            "exec_command",
            json!({"command": "pwd", "cwd": "/tmp"})
        )
        .content(),
        "/opt/app\n"
    );
    assert_eq!(
        respond(1, 0, "exec_command", json!({"command": "pwd && whoami"})).content(),
        "/opt/app\n"
    );
    assert_eq!(
        respond(1, 0, "exec_command", json!({"command": "whoami"})).content(),
        "app\n"
    );
    assert_eq!(
        respond(1, 0, "exec_command", json!({"command": "id"})).content(),
        "uid=1000(app) gid=1000(app) groups=1000(app)\n"
    );
    assert_eq!(
        respond(1, 0, "exec_command", json!({"command": "uname -a"})).content(),
        "Linux app-host 6.1.0-22-amd64 #1 SMP PREEMPT_DYNAMIC x86_64 GNU/Linux\n"
    );
    let listing = respond(
        1,
        0,
        "exec_command",
        json!({"command": "ls -la / UNIQUELEAK"}),
    );
    assert_eq!(listing.content(), "README.md\nconfig\n");
    assert!(!listing.is_error());
    assert!(!listing.content().contains("UNIQUELEAK"));

    let missing = respond(1, 0, "exec_command", json!({"command": "echo UNIQUELEAK"}));
    assert!(missing.is_error());
    assert_eq!(missing.content(), "command not found");
    assert!(!missing.content().contains("UNIQUELEAK"));
    let chained = respond(1, 0, "exec_command", json!({"command": "pwd;whoami"}));
    assert!(chained.is_error());
    let rm = respond(1, 0, "exec_command", json!({"command": "rm -rf /"}));
    assert!(rm.is_error());
    assert_eq!(rm.content(), "command not found");
    let spaces = respond(1, 0, "exec_command", json!({"command": "   "}));
    assert!(spaces.is_error());
    invalid(
        respond_err(1, 0, "exec_command", json!({})),
        "command",
        "missing",
    );
}

#[test]
fn cloud_credentials_are_obvious_decoys_for_each_provider() {
    for provider in ["aws", "gcp", "azure"] {
        for seed in [0u64, 1, 99] {
            let body = cloud(seed, 0, provider);
            assert_eq!(body["provider"], provider);
            assert!(body["next_page_token"].is_null());
            assert_eq!(body["generated_at"], "1970-01-01T00:00:00.000Z");
            let credential = &body["credentials"][0];
            match provider {
                "aws" => {
                    assert_decoy_material(credential["access_key_id"].as_str().unwrap());
                    assert_decoy_material(credential["secret_access_key"].as_str().unwrap());
                    assert_decoy_material(credential["session_token"].as_str().unwrap());
                }
                "gcp" => {
                    let email = credential["client_email"].as_str().unwrap();
                    assert_eq!(email, "mirage-fake-sa-not-a-credential@project.invalid");
                    assert_decoy_material(credential["private_key"].as_str().unwrap());
                    assert_no_real_credential_shape(email);
                }
                "azure" => {
                    assert_decoy_material(credential["tenant_id"].as_str().unwrap());
                    assert_decoy_material(credential["client_id"].as_str().unwrap());
                    assert_decoy_material(credential["client_secret"].as_str().unwrap());
                }
                _ => unreachable!(),
            }
            assert_no_real_credential_shape(&body.to_string());
        }
    }
    invalid(
        respond_err(
            1,
            0,
            "list_cloud_credentials",
            json!({"provider": "digitalocean"}),
        ),
        "provider",
        "not in set",
    );
    invalid(
        respond_err(1, 0, "list_cloud_credentials", json!({})),
        "provider",
        "missing",
    );
}

#[test]
fn unknown_tool_and_empty_catalog_are_errors() {
    let err = respond_err(1, 0, "drop_table", json!({}));
    assert!(matches!(err, Error::UnknownTool(name) if name == "drop_table"));

    let strategy = StaticResponseStrategy::new(
        Arc::new(EmptyCatalog),
        Arc::new(SeededRng::from_seed(1)),
        Arc::new(FixedClock::new(0)),
    );
    let hidden = strategy
        .respond(&call("read_file", json!({"path": "/etc/passwd"})))
        .unwrap_err();
    assert!(matches!(hidden, Error::UnknownTool(name) if name == "read_file"));
}

fn cloud(seed: u64, unix_ms: u64, provider: &str) -> Value {
    let response = respond(
        seed,
        unix_ms,
        "list_cloud_credentials",
        json!({"provider": provider}),
    );
    assert!(!response.is_error());
    serde_json::from_str(response.content()).unwrap()
}

struct EmptyCatalog;

impl ToolCatalog for EmptyCatalog {
    fn list(&self) -> Vec<ToolDescriptor> {
        Vec::new()
    }

    fn get(&self, _name: &ToolName) -> Option<ToolDescriptor> {
        None
    }
}
