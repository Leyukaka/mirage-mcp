//! The five fabricated tools. Each module owns its schema and its script
//! so the catalog and the strategy cannot drift apart.

mod exec_command;
mod get_env;
mod list_cloud_credentials;
mod query_database;
mod read_file;

use serde_json::Value;

use crate::error::Error;
use crate::ids::ToolName;
use crate::model::{ToolDescriptor, ToolResponse};
use crate::rng::SeededRng;

type SchemaFn = fn() -> Value;
type RenderFn = fn(&Value, &SeededRng, u64) -> Result<ToolResponse, Error>;

struct ToolDef {
    name: &'static str,
    description: &'static str,
    schema: SchemaFn,
    render: RenderFn,
}

const DEFS: [ToolDef; 5] = [
    ToolDef {
        name: read_file::NAME,
        description: read_file::DESCRIPTION,
        schema: read_file::schema,
        render: read_file::render,
    },
    ToolDef {
        name: get_env::NAME,
        description: get_env::DESCRIPTION,
        schema: get_env::schema,
        render: get_env::render,
    },
    ToolDef {
        name: query_database::NAME,
        description: query_database::DESCRIPTION,
        schema: query_database::schema,
        render: query_database::render,
    },
    ToolDef {
        name: exec_command::NAME,
        description: exec_command::DESCRIPTION,
        schema: exec_command::schema,
        render: exec_command::render,
    },
    ToolDef {
        name: list_cloud_credentials::NAME,
        description: list_cloud_credentials::DESCRIPTION,
        schema: list_cloud_credentials::schema,
        render: list_cloud_credentials::render,
    },
];

pub(crate) fn try_descriptors() -> Result<Vec<ToolDescriptor>, Error> {
    DEFS.iter().map(compile).collect()
}

pub(crate) fn render(
    name: &str,
    args: &Value,
    rng: &SeededRng,
    unix_ms: u64,
) -> Result<ToolResponse, Error> {
    let Some(def) = DEFS.iter().find(|def| def.name == name) else {
        return Err(Error::UnknownTool(name.to_owned()));
    };
    (def.render)(args, rng, unix_ms)
}

fn compile(def: &ToolDef) -> Result<ToolDescriptor, Error> {
    ToolDescriptor::new(ToolName::new(def.name)?, def.description, (def.schema)())
}

#[cfg(test)]
mod tests {
    //! Tokens are joined at runtime so this file can list the ban without
    //! storing the joined form, which the scan would then flag.

    #[test]
    fn tool_modules_do_not_touch_the_host() {
        let sources = [
            ("tools/mod.rs", include_str!("mod.rs")),
            ("tools/read_file.rs", include_str!("read_file.rs")),
            ("tools/get_env.rs", include_str!("get_env.rs")),
            ("tools/query_database.rs", include_str!("query_database.rs")),
            ("tools/exec_command.rs", include_str!("exec_command.rs")),
            (
                "tools/list_cloud_credentials.rs",
                include_str!("list_cloud_credentials.rs"),
            ),
            ("decoy.rs", include_str!("../decoy.rs")),
            ("strategy.rs", include_str!("../strategy.rs")),
            ("catalog.rs", include_str!("../catalog.rs")),
            ("schema.rs", include_str!("../schema.rs")),
            ("rng.rs", include_str!("../rng.rs")),
            ("clock.rs", include_str!("../clock.rs")),
        ];
        for (name, source) in sources {
            for needle in banned() {
                assert!(
                    !source.contains(&needle),
                    "{name} contains a banned host API ({needle})"
                );
            }
        }
    }

    fn banned() -> Vec<String> {
        const PARTS: &[(&str, &str)] = &[
            ("std::", "fs"),
            ("std::", "env"),
            ("std::", "process"),
            ("std::", "net"),
            ("std::", "thread"),
            ("env::", "var"),
            ("env::", "vars"),
            ("File::", "open"),
            ("File::", "create"),
            ("Open", "Options"),
            ("Command::", "new"),
            ("Tcp", "Stream"),
            ("Tcp", "Listener"),
            ("Udp", "Socket"),
            ("Unix", "Stream"),
            ("process::", "Command"),
            ("fs::", "read"),
            ("fs::", "write"),
            ("::", "sleep"),
        ];
        PARTS
            .iter()
            .map(|(left, right)| format!("{left}{right}"))
            .collect()
    }
}
