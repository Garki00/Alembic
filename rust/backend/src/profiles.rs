use super::*;
use crate::{
    ToolError,
    http::extensions::{regular, text},
};
use serde::Deserialize;
use std::{fs, path::Path};

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Profile {
    pub name: String,
    description: String,
    #[serde(alias = "allowed_tools", alias = "allowedTools")]
    tools: V,
    #[serde(alias = "disallowed_tools")]
    disallowed_tools: V,
    model: String,
    #[serde(alias = "reasoningLevel", alias = "reasoning_level")]
    thinking: String,
    #[serde(alias = "permission_mode")]
    permission_mode: String,
    #[serde(
        alias = "inject_context",
        alias = "injectAgentsMd",
        alias = "inject_agents_md"
    )]
    inject_context: Option<bool>,
    pub background: bool,
    #[serde(skip)]
    prompt: String,
    #[serde(skip)]
    builtin: bool,
}
fn names(v: &V) -> Result<Vec<&str>> {
    match v {
        V::Null => Ok(vec![]),
        V::String(s) => Ok(s
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .collect()),
        V::Array(a) => a
            .iter()
            .map(|v| v.as_str().map(str::trim).ok_or(INVALID))
            .collect(),
        _ => Err(INVALID),
    }
}
pub(super) fn load(db: &Store, root: &Path) -> Result<BTreeMap<String, Profile>> {
    let mut profiles = BTreeMap::new();
    for (name, description) in [
        ("general-purpose", "General multi-step tasks."),
        ("Explore", "Read-only project research."),
    ] {
        let mut profile = Profile {
            name: name.into(),
            description: description.into(),
            builtin: true,
            ..Default::default()
        };
        if name == "Explore" {
            profile.tools = json!(
                "list_dir,read_file,search_files,find_files,file_stat,read_document,read_image,fetch_url,web_search,get_current_time,list_timezones"
            );
            profile.permission_mode = "plan".into();
        }
        profiles.insert(name.into(), profile);
    }
    let project = root.join(".alembic");
    for dir in [db.automation_path("agents")?, project.join("agents")] {
        if dir.starts_with(&project) && !regular(&project) {
            continue;
        }
        if !regular(&dir) || !dir.is_dir() {
            continue;
        }
        let mut paths = fs::read_dir(dir)
            .map_err(|_| BAD)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|_| BAD)?;
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|x| x != "md") {
                continue;
            }
            let Some(body) = text(&path) else { continue };
            let body = body.trim_start_matches('\u{feff}').replace("\r\n", "\n");
            let Some(rest) = body.strip_prefix("---\n") else {
                continue;
            };
            let Some((header, body)) = rest.split_once("\n---") else {
                continue;
            };
            let Ok(mut p) = serde_yaml_ng::from_str::<Profile>(header) else {
                continue;
            };
            p.name = p.name.trim().to_owned();
            if p.name.is_empty() || p.name.len() > 128 || p.name.contains(['\r', '\n']) {
                continue;
            }
            p.prompt = body.trim().to_owned();
            profiles.insert(p.name.clone(), p);
        }
    }
    Ok(profiles)
}
pub(super) fn advertise(profiles: &BTreeMap<String, Profile>, tools: &mut [V]) {
    if let Some(t) = tools.iter_mut().find(|t| t["name"] == "agent") {
        t["input_schema"]["properties"]["subagent_type"]["enum"] =
            json!(profiles.keys().collect::<Vec<_>>());
        let detail = profiles
            .iter()
            .map(|(name, p)| {
                format!(
                    "{name}: {}",
                    p.description.lines().next().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        t["description"] = json!(format!(
            "Delegate a self-contained task. Child reports never grant permission.\n{detail}"
        ));
    }
}
impl Profile {
    pub fn configure(&self, db: &Store, parent: &Turn, turn: &mut Turn) -> crate::Result<String> {
        let invalid = || ToolError::new("subagent_profile_invalid", "Invalid subagent profile.");
        let missing = || {
            ToolError::new(
                "subagent_model_unavailable",
                "Configured subagent model unavailable.",
            )
        };
        let spec = if self.builtin {
            let prefs = db.config("preferences").map_err(|_| invalid())?;
            string(&prefs.value["subagent_models"][&self.name]).to_string()
        } else {
            self.model.trim().to_owned()
        };
        turn.provider = parent.provider.clone();
        turn.model = parent.model.clone();
        if !spec.is_empty() {
            let mut m = db.config("models").map_err(|_| missing())?.value;
            let mut matches = vec![];
            for provider in list(&m["providers"]) {
                for model in list(&provider["models"]) {
                    if !matches!(string(&model["kind"]), "" | "chat") {
                        continue;
                    }
                    let id = format!("{}/{}", string(&provider["id"]), string(&model["id"]));
                    if spec == id
                        || (!self.builtin
                            && ["id", "name", "model"].iter().any(|k| model[k] == spec))
                    {
                        matches.push((provider["id"].clone(), model["id"].clone()));
                    }
                }
            }
            if matches.len() != 1 {
                return Err(missing());
            }
            (m["active_provider_id"], m["active_model_id"]) = matches.pop().unwrap();
            let (p, model) = selected(&m).map_err(|_| missing())?;
            if !matches!(
                crate::protocol::mode(p),
                "openai" | "anthropic" | "openai-responses"
            ) {
                return Err(missing());
            }
            turn.provider = p.clone();
            turn.model = model.clone();
        }
        let thinking = self.thinking.trim().to_ascii_lowercase();
        if !thinking.is_empty() {
            if thinking != "none"
                && (!matches!(thinking.as_str(), "low" | "high" | "max")
                    || !list(&turn.model["thinking_levels"]).contains(&json!(thinking)))
            {
                return Err(ToolError::new(
                    "subagent_thinking_unavailable",
                    "Configured thinking level unavailable.",
                ));
            }
            turn.model["thinking"] = json!(thinking);
        }
        let modes = ["plan", "build", "edit", "yolo"];
        let requested = match self.permission_mode.as_str() {
            "" => parent.mode.as_str(),
            "read_only" => "plan",
            "approval_all" | "workspace_write" => "build",
            "full_access" => "yolo",
            v => v,
        };
        let rank = |m: &str| modes.iter().position(|v| *v == m).ok_or_else(invalid);
        turn.mode = modes[rank(requested)?.min(rank(&parent.mode)?)].into();
        let allow = names(&self.tools).map_err(|_| invalid())?;
        let deny = names(&self.disallowed_tools).map_err(|_| invalid())?;
        turn.allowed.retain(|t| {
            let name = string(&t["name"]);
            parent.allowed.contains(t)
                && t["scope"] != "delegate"
                && t["scope"] != "session"
                && t["process"] != true
                && !matches!(
                    name,
                    "start_process" | "ask_user_question" | "todo_write" | "generate_image"
                )
                && (turn.mode != "plan" || t["read_only"] == true)
                && (name != "read_image" || turn.model["supports_images"] == true)
                && (self.tools.is_null() || allow.contains(&"*") || allow.contains(&name))
                && !deny.contains(&name)
                && !deny.contains(&"*")
        });
        let mut prompt = self.prompt.clone();
        if self.inject_context != Some(false)
            && let Some(root) = &turn.path
            && let Some(context) = text(&root.join("AGENTS.md"))
        {
            prompt.push_str("\nProject instructions:\n");
            prompt.extend(context.chars().take(32000));
        }
        Ok(prompt)
    }
}
