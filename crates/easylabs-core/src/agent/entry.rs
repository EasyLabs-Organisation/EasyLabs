//! What a person enters in the program their agent runs in, so that it starts the server.

use serde_json::json;
use std::path::Path;

/// The entry for the settings of an agent program that makes it start `program`, the command
/// line of EasyLabs, for the project in `folder`: JSON in the form most of these programs
/// read (`mcpServers`). It holds no secret, only the two paths.
pub fn agent_client_entry(program: &Path, folder: &Path) -> String {
    let entry = json!({
        "mcpServers": {
            "easylabs": {
                "command": plain(program),
                "args": ["mcp", "--project", plain(folder)],
            },
        },
    });
    format!("{entry:#}")
}

/// `path` as people write it: without the prefix Windows puts before resolved paths, which
/// some programs cannot read.
fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_entry_names_the_program_and_the_folder_as_people_write_them() {
        for (folder, written) in [
            (r"\\?\C:\work\my lab", r"C:\work\my lab"),
            (r"\\?\UNC\server\share\lab", r"\\server\share\lab"),
            ("/home/me/lab", "/home/me/lab"),
        ] {
            let text = agent_client_entry(Path::new("easylabs"), Path::new(folder));
            let entry: Value = serde_json::from_str(&text).unwrap();
            let server = &entry["mcpServers"]["easylabs"];
            assert_eq!(server["command"], "easylabs");
            assert_eq!(server["args"], json!(["mcp", "--project", written]));
        }
    }
}
