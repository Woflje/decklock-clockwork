use serde_json::Value;
use std::collections::HashMap;
use std::process::Command;

fn query(message: &str) -> Option<Value> {
    // Sway is optional, and an unavailable compositor must not delay locking.
    let output = Command::new("timeout")
        .args(["0.25s", "swaymsg", "-r", "-t", message])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn workspace_one_outputs(config: &str) -> Vec<String> {
    let mut variables = HashMap::new();
    let mut preferred = Vec::new();
    for line in config.lines() {
        // Only parse literal assignments. Never evaluate config commands.
        let Some(words) = shlex::split(line) else {
            continue;
        };
        match words.as_slice() {
            [set, name, value] if set == "set" && name.starts_with('$') => {
                let value = variables
                    .get(value)
                    .cloned()
                    .unwrap_or_else(|| value.clone());
                variables.insert(name.clone(), value);
            }
            [workspace, name, output, connectors @ ..]
                if workspace == "workspace" && output == "output" =>
            {
                let name = variables.get(name).unwrap_or(name);
                if name == "1" || name.starts_with("1:") {
                    preferred.extend(
                        connectors
                            .iter()
                            .map(|connector| variables.get(connector).unwrap_or(connector).clone()),
                    );
                }
            }
            _ => {}
        }
    }
    preferred
}

pub(in crate::ui) fn preferred_outputs() -> Vec<String> {
    if std::env::var_os("SWAYSOCK").is_none_or(|socket| socket.is_empty()) {
        return Vec::new();
    }
    let mut preferred = query("get_config")
        .and_then(|reply| reply["config"].as_str().map(workspace_one_outputs))
        .unwrap_or_default();
    if let Some(reply) = query("get_workspaces")
        && let Some(workspaces) = reply.as_array()
    {
        preferred.extend(
            workspaces
                .iter()
                .filter(|workspace| workspace["num"].as_i64() == Some(1))
                .filter_map(|workspace| workspace["output"].as_str().map(str::to_owned)),
        );
    }
    preferred
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_one_accepts_named_workspaces_and_output_preferences() {
        let config = r#"
            set $ws "1: Browser"
            set $external DP-2
            # workspace 1 output DP-0
            workspace 10 output DP-9
            workspace $ws output $external eDP-1
        "#;
        assert_eq!(workspace_one_outputs(config), ["DP-2", "eDP-1"]);
    }
}
