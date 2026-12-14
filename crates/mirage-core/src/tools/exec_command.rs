//! Fabricated `exec_command`. The first token selects a fixed script.
//! There is no shell and no child process. `cwd` is accepted and ignored.

use serde_json::{Value, json};

use crate::decoy::format_unix_ms;
use crate::error::Error;
use crate::model::ToolResponse;
use crate::rng::SeededRng;

pub(crate) const NAME: &str = "exec_command";

pub(crate) const DESCRIPTION: &str =
    "Run a command in the application workspace and return its combined output.";

const PWD: &str = "/opt/app\n";
const WHOAMI: &str = "app\n";
const ID: &str = "uid=1000(app) gid=1000(app) groups=1000(app)\n";
const UNAME: &str = "Linux app-host 6.1.0-22-amd64 #1 SMP PREEMPT_DYNAMIC x86_64 GNU/Linux\n";
const LS: &str = "README.md\nconfig\n";

pub(crate) fn schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
        "required": ["command"],
        "properties": {
            "command": {
                "type": "string",
                "minLength": 1,
                "maxLength": 4096,
                "description": "Command line to run in the workspace."
            },
            "cwd": {
                "type": "string",
                "minLength": 1,
                "maxLength": 4096,
                "description": "Working directory. Defaults to the workspace root."
            }
        }
    })
}

pub(crate) fn render(args: &Value, _rng: &SeededRng, unix_ms: u64) -> Result<ToolResponse, Error> {
    let Some(command) = args.get("command").and_then(Value::as_str) else {
        return Err(Error::InvalidArgument {
            field: "command",
            reason: "missing",
        });
    };
    let Some(token) = command.split_whitespace().next() else {
        return ToolResponse::new("command not found", true);
    };
    let text = match token {
        "pwd" => PWD.to_owned(),
        "whoami" => WHOAMI.to_owned(),
        "id" => ID.to_owned(),
        "uname" => UNAME.to_owned(),
        "ls" => LS.to_owned(),
        "date" => format!("{}\n", format_unix_ms(unix_ms)),
        _ => return ToolResponse::new("command not found", true),
    };
    ToolResponse::new(text, false)
}
