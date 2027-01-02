//! Bot experience editor state. Original Worker owns authorization, real
//! paths/files/locks, backup/rollback and model/promotion behavior. This
//! participant accepts only the original virtual folder and scoped receipts.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExperienceFile {
    Lessons,
    Ledger,
}
impl ExperienceFile {
    pub fn key(self) -> &'static str {
        match self {
            Self::Lessons => "lessons",
            Self::Ledger => "ledger",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExperienceMode {
    Off,
    Ask,
    Auto,
}
impl ExperienceMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Auto => "auto",
        }
    }
    pub fn from_entry(v: &Value) -> Option<Self> {
        match v
            .get("experienceMode")
            .and_then(Value::as_str)
            .unwrap_or("off")
        {
            "off" => Some(Self::Off),
            "ask" => Some(Self::Ask),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExperienceFolderChoice {
    pub id: String,
    pub label: String,
}
pub(crate) fn valid_folder(s: &str) -> bool {
    s == "/workspace"
        || s.strip_prefix("/knowledge/").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 128
                && !id.contains('/')
                && !id.contains('\\')
                && id != "."
                && id != ".."
        })
}
pub(crate) fn folder_from_entry(v: &Value) -> Option<String> {
    let f = v
        .get("experienceFolder")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("/workspace");
    valid_folder(f).then(|| f.into())
}
pub(crate) fn parse_folders(v: &Value) -> Result<Vec<ExperienceFolderChoice>, String> {
    let rows = v
        .get("writableFolders")
        .and_then(Value::as_array)
        .ok_or("Malformed original writable folder list")?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in rows {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| valid_folder(s))
            .ok_or("Invalid writable folder identity")?;
        let leaf = item
            .get("leaf")
            .and_then(Value::as_str)
            .ok_or("Missing writable folder name")?;
        let parent = item
            .get("parent")
            .and_then(Value::as_str)
            .ok_or("Missing writable folder description")?;
        if item.get("path").and_then(Value::as_str) != Some(format!("{id}/experience").as_str())
            || !seen.insert(id.to_string())
        {
            return Err("Malformed or duplicate writable folder".into());
        }
        // Never store the original response's physicalPath/physical field.
        out.push(ExperienceFolderChoice {
            id: id.into(),
            label: if id == "/workspace" {
                format!("{leaf} · {parent}")
            } else {
                // Original parent is an OS path; the scoped virtual choice
                // does not need it.
                format!("{leaf} · {id}")
            },
        });
    }
    if !seen.contains("/workspace") {
        return Err("Missing original workspace writable folder".into());
    }
    Ok(out)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceBackup {
    pub backup_id: String,
    pub at: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceDocument {
    pub mode: ExperienceMode,
    pub folder: String,
    pub display_path: String,
    pub lessons_markdown: String,
    pub ledger_markdown: String,
    pub lessons_count: u64,
    pub standing_count: u64,
    pub ledger_count: u64,
    pub backups: Vec<ExperienceBackup>,
}
impl ExperienceDocument {
    pub(crate) fn parse(v: Value, folder: &str, mode: ExperienceMode) -> Result<Self, String> {
        let text = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("Invalid experience {k}"))
        };
        let count = |k: &str| {
            v.get(k)
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("Invalid experience {k}"))
        };
        if text("folder")? != folder
            || !valid_folder(folder)
            || text("displayPath")? != format!("{folder}/experience")
            || text("mode")? != mode.key()
        {
            return Err("Foreign or stale experience folder/mode receipt".into());
        }
        let mut backups = Vec::new();
        let mut seen = BTreeSet::new();
        for item in v
            .get("backups")
            .and_then(Value::as_array)
            .ok_or("Missing original experience backups")?
        {
            let id = item
                .get("backupId")
                .and_then(Value::as_str)
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 160
                        && !s.contains('/')
                        && !s.contains('\\')
                        && *s != "."
                        && *s != ".."
                })
                .ok_or("Invalid backup identity")?;
            if !seen.insert(id) {
                return Err("Duplicate experience backup identity".into());
            }
            backups.push(ExperienceBackup {
                backup_id: id.into(),
                at: item
                    .get("at")
                    .and_then(Value::as_str)
                    .ok_or("Invalid backup timestamp")?
                    .into(),
            });
        }
        let lessons_count = count("lessonsCount")?;
        let standing_count = count("standingCount")?;
        if standing_count > 12 || standing_count > lessons_count {
            return Err("Invalid experience standing count".into());
        }
        Ok(Self {
            mode,
            folder: folder.into(),
            display_path: format!("{folder}/experience"),
            lessons_markdown: text("lessonsMarkdown")?,
            ledger_markdown: text("ledgerMarkdown")?,
            lessons_count,
            standing_count,
            ledger_count: count("ledgerCount")?,
            backups,
        })
    }
    pub fn markdown(&self, file: ExperienceFile) -> &str {
        match file {
            ExperienceFile::Lessons => &self.lessons_markdown,
            ExperienceFile::Ledger => &self.ledger_markdown,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceSession {
    pub bot_id: String,
    pub epoch: u64,
    pub file: ExperienceFile,
    pub folder: String,
    pub mode: ExperienceMode,
    pub document: Option<ExperienceDocument>,
    pub draft: Option<String>,
    pub stale: bool,
}
impl ExperienceSession {
    pub fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            self.document
                .as_ref()
                .is_none_or(|v| d != v.markdown(self.file))
        })
    }
    pub(crate) fn eligible(&self, bot: &Value) -> bool {
        ExperienceMode::from_entry(bot) == Some(self.mode)
            && folder_from_entry(bot).as_deref() == Some(&self.folder)
            && self.mode != ExperienceMode::Off
    }
}
