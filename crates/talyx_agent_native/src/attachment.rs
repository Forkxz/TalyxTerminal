//! User-selected attachment capability boundary. Shell supplies bytes from
//! its own explicit authorized picker; this module never reads a path.
use crate::Scope;
use serde::{Deserialize, Serialize};
pub const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
pub const CHUNK_BYTES: usize = 128 * 1024;
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentPickerIntent {
    pub scope: Scope,
    pub conversation_id: String,
    pub selection_epoch: u64,
    pub token: u64,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PickedAttachmentInfo {
    pub name: String,
    pub mime: String,
    pub size: usize,
}
pub(crate) struct PickedAttachment {
    pub(crate) info: PickedAttachmentInfo,
    pub(crate) bytes: Vec<u8>,
}
impl PickedAttachment {
    pub(crate) fn new(name: String, bytes: Vec<u8>) -> Option<Self> {
        if name.is_empty()
            || name.chars().count() > 200
            || name.contains(['/', '\\', '\0'])
            || bytes.len() > MAX_ATTACHMENT_BYTES
        {
            return None;
        }
        let mime = attachment_type(&name)?.into();
        Some(Self {
            info: PickedAttachmentInfo {
                name,
                mime,
                size: bytes.len(),
            },
            bytes,
        })
    }
}
pub(crate) struct RawUpload {
    pub(crate) chat: String,
    pub(crate) epoch: u64,
    pub(crate) file: PickedAttachment,
    pub(crate) id: Option<String>,
    pub(crate) offset: usize,
    pub(crate) retired: bool,
}
pub fn attachment_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "txt" | "tsv" | "jsonl" | "log" | "py" | "pine" | "mq4" | "mq5" | "mqh" | "ts" | "tsx"
        | "js" | "jsx" | "mjs" | "cjs" | "yaml" | "yml" | "toml" | "sql" | "sh" | "ps1" | "bat"
        | "css" | "html" | "htm" | "xml" | "ini" | "cfg" | "conf" | "env" | "c" | "h" | "cpp"
        | "hpp" | "rs" | "go" | "java" | "cs" | "rb" | "r" => "text/plain",
        _ => return None,
    })
}
pub(crate) fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b & 15) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
