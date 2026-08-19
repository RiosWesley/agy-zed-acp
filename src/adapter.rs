use fs2::FileExt;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

use crate::types::*;

pub struct Adapter {
    pub sessions: HashMap<String, Session>,
    pub working_dir: String,
    pub conversations_dir: PathBuf,
    pub state_file: PathBuf,
    pub available_models: Option<Vec<String>>,
}

impl Adapter {
    pub fn new() -> Self {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().to_string());

        let state_dir = PathBuf::from(&home).join(".openab").join("agy-acp");

        let working_dir = std::env::var("AGY_WORKING_DIR")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|path| path.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().to_string());

        Self {
            sessions: HashMap::new(),
            working_dir,
            conversations_dir: PathBuf::from(&home)
                .join(".gemini")
                .join("antigravity-cli")
                .join("conversations"),
            state_file: state_dir.join("sessions.json"),
            available_models: None,
        }
    }

    // --- Model cache ---

    pub fn models_cache_path(&self) -> PathBuf {
        self.state_file.with_file_name("models_cache.json")
    }

    pub fn load_cached_models(&self) -> Option<Vec<String>> {
        let path = self.models_cache_path();
        let content = fs::read_to_string(&path).ok()?;
        serde_json::from_str::<Vec<String>>(&content)
            .ok()
            .filter(|v| !v.is_empty())
    }

    pub fn save_models_cache(&self, models: &[String]) {
        if let Some(parent) = self.models_cache_path().parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(models) {
            let tmp = self.models_cache_path().with_extension("tmp");
            if fs::write(&tmp, &json).is_ok() {
                let _ = fs::rename(&tmp, self.models_cache_path());
            }
        }
    }

    pub fn static_fallback_models() -> Vec<String> {
        vec![
            "Gemini 3.5 Flash (Medium)".to_string(),
            "Gemini 3.5 Flash (High)".to_string(),
            "Gemini 3.5 Flash (Low)".to_string(),
            "Gemini 3.1 Pro (Low)".to_string(),
            "Gemini 3.1 Pro (High)".to_string(),
        ]
    }

    /// Resolve the `agy` binary path.
    pub fn agy_bin() -> String {
        std::env::var("AGY_BIN").unwrap_or_else(|_| {
            if cfg!(windows) {
                "agy.exe".to_string()
            } else {
                "/usr/local/bin/agy".to_string()
            }
        })
    }

    /// Build PATH using the separator expected by the current operating system.
    pub fn augmented_path() -> String {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().to_string());

        let base = std::env::var_os("PATH").unwrap_or_default();

        let mut paths = vec![
            PathBuf::from(&home).join("bin"),
            PathBuf::from(&home).join(".local").join("bin"),
            PathBuf::from(&home)
                .join(".local")
                .join("share")
                .join("fnm")
                .join("aliases")
                .join("default")
                .join("bin"),
        ];

        paths.extend(std::env::split_paths(&base));

        std::env::join_paths(paths)
            .unwrap_or(base)
            .to_string_lossy()
            .to_string()
    }

    pub fn fetch_available_models() -> Vec<String> {
        std::process::Command::new(Self::agy_bin())
            .arg("models")
            .env("PATH", Self::augmented_path())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get_available_models(&mut self) -> &[String] {
        if self.available_models.is_none() {
            let models = Self::fetch_available_models();
            if !models.is_empty() {
                eprintln!(
                    "[agy-acp] fetched {} models from `agy models`, updating cache",
                    models.len()
                );
                self.save_models_cache(&models);
                self.available_models = Some(models);
            } else if let Some(cached) = self.load_cached_models() {
                eprintln!(
                    "[agy-acp] `agy models` failed, using cached model list ({} models)",
                    cached.len()
                );
                self.available_models = Some(cached);
            } else {
                eprintln!(
                    "[agy-acp] `agy models` failed and no cache found, using hardcoded fallback"
                );
                self.available_models = Some(Self::static_fallback_models());
            }
        }
        self.available_models.as_ref().unwrap()
    }

    pub fn config_options_json(&mut self, model_id: Option<&str>) -> Value {
        let models = self.get_available_models();
        if models.is_empty() {
            return json!([]);
        }
        let current = model_id
            .or_else(|| models.first().map(|s| s.as_str()))
            .unwrap_or("");
        let options: Vec<Value> = models
            .iter()
            .map(|name| json!({ "value": name, "name": name }))
            .collect();
        json!([{
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": current,
            "options": options,
        }])
    }

    // --- State persistence ---

    fn lock_state_file(&self) -> Option<fs::File> {
        if let Some(parent) = self.state_file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let lock_path = self.state_file.with_extension("lock");
        let lock_file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .ok()?;
        lock_file.lock_exclusive().ok()?;
        Some(lock_file)
    }

    fn load_store_inner(&self) -> SessionStore {
        let Some(file) = fs::File::open(&self.state_file).ok() else {
            return SessionStore::default();
        };
        serde_json::from_reader(&file).unwrap_or_default()
    }

    pub fn load_store(&self) -> SessionStore {
        let _lock = self.lock_state_file();
        self.load_store_inner()
    }

    pub fn restore_session(&self, session_id: &str) -> Option<(String, i64, Option<String>)> {
        let store = self.load_store();
        store.sessions.get(session_id).and_then(|s| {
            s.conversation_id
                .clone()
                .map(|cid| (cid, s.last_step_idx, s.model_id.clone()))
        })
    }

    pub fn persist_session(
        &self,
        session_id: &str,
        conversation_id: Option<&str>,
        last_step_idx: i64,
        model_id: Option<&str>,
    ) {
        let Some(_lock) = self.lock_state_file() else {
            return;
        };
        let mut store = self.load_store_inner();
        store.sessions.insert(
            session_id.to_string(),
            StoredSession {
                conversation_id: conversation_id.map(String::from),
                last_step_idx,
                model_id: model_id.map(String::from),
            },
        );
        let tmp = self.state_file.with_extension("tmp");
        if let Ok(file) = fs::File::create(&tmp) {
            if serde_json::to_writer_pretty(&file, &store).is_ok() {
                let _ = fs::rename(&tmp, &self.state_file);
            }
        }
    }

    // --- Conversation snapshot ---

    pub fn conversation_snapshot(&self) -> HashSet<String> {
        let Ok(entries) = fs::read_dir(&self.conversations_dir) else {
            return HashSet::new();
        };
        entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let path = e.path();
                if path.extension().map(|x| x == "db").unwrap_or(false) {
                    path.file_stem().map(|s| s.to_string_lossy().to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn new_conversation_id(&self, before: &HashSet<String>) -> Option<String> {
        let after = self.conversation_snapshot();
        let mut created: Vec<_> = after.difference(before).collect();
        if created.is_empty() {
            return None;
        }
        if created.len() > 1 {
            eprintln!(
                "[agy-acp] WARN: multiple new agy conversation files appeared; refusing to bind"
            );
            return None;
        }
        Some(created.remove(0).clone())
    }

    // --- Session management ---

    pub fn evict_if_needed(&mut self) {
        const MAX_SESSIONS: usize = 64;
        while self.sessions.len() >= MAX_SESSIONS {
            if let Some(key) = self.sessions.keys().next().cloned() {
                self.sessions.remove(&key);
            }
        }
    }

    pub fn restore_session_state(&mut self, session_id: &str) -> bool {
        let Some((conversation_id, last_step_idx, model_id)) = self.restore_session(session_id)
        else {
            return false;
        };
        if !self.sessions.contains_key(session_id) {
            self.evict_if_needed();
        }
        self.sessions.insert(
            session_id.to_string(),
            Session {
                conversation_id: Some(conversation_id),
                last_step_idx,
                model_id,
            },
        );
        true
    }

    // --- JSON-RPC handlers ---

    pub fn handle_initialize(&self, id: Value) -> JsonRpcResponse {
        JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                            "protocolVersion": 1,
                            "agentInfo": { "name": "agy", "version": env!("CARGO_PKG_VERSION") },
                            "agentCapabilities": {
                "streaming": true,
                "loadSession": true,
                "promptCapabilities": {
                    "image": true,
                    "audio": false,
                    "embeddedContext": true
                }
            },
                        })),
            error: None,
        }
    }

    pub fn handle_session_new(&mut self, id: Value, params: &Value) -> JsonRpcResponse {
        if let Some(cwd) = params
            .get("cwd")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
        {
            self.working_dir = cwd.to_string();
            eprintln!("[agy-acp] session workspace: {}", self.working_dir);
        }

        let session_id = Uuid::new_v4().to_string();
        self.evict_if_needed();
        self.sessions.insert(
            session_id.clone(),
            Session {
                conversation_id: None,
                last_step_idx: -1,
                model_id: None,
            },
        );
        let config_options = self.config_options_json(None);
        JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "sessionId": session_id, "configOptions": config_options })),
            error: None,
        }
    }

    pub fn handle_session_load(&mut self, id: Value, params: &Value) -> JsonRpcResponse {
        if let Some(cwd) = params
            .get("cwd")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
        {
            self.working_dir = cwd.to_string();
            eprintln!("[agy-acp] loaded session workspace: {}", self.working_dir);
        }

        let session_id = params
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if session_id.is_empty() {
            return JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(json!({"code":-32602,"message":"missing sessionId"})),
            };
        }
        if self.restore_session_state(session_id) {
            let model_id = self
                .sessions
                .get(session_id)
                .and_then(|s| s.model_id.clone());
            let config_options = self.config_options_json(model_id.as_deref());
            return JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({ "sessionId": session_id, "configOptions": config_options })),
                error: None,
            };
        }
        JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(
                json!({"code":-32000,"message":format!("unknown sessionId: {session_id}")}),
            ),
        }
    }

    pub fn handle_session_set_config_option(
        &mut self,
        id: Value,
        params: &Value,
    ) -> JsonRpcResponse {
        let session_id = params
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let config_id = params
            .get("configId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let value = params.get("value").and_then(|v| v.as_str()).unwrap_or("");

        if session_id.is_empty() || config_id != "model" || value.is_empty() {
            return JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(
                    json!({"code":-32602,"message":"missing sessionId, configId, or value"}),
                ),
            };
        }
        if !self.sessions.contains_key(session_id) {
            let _ = self.restore_session_state(session_id);
        }
        let Some(session) = self.sessions.get_mut(session_id) else {
            return JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(
                    json!({"code":-32000,"message":format!("unknown sessionId: {session_id}")}),
                ),
            };
        };
        session.model_id = Some(value.to_string());
        let conv_id = session.conversation_id.clone();
        let last_step_idx = session.last_step_idx;
        self.persist_session(session_id, conv_id.as_deref(), last_step_idx, Some(value));
        let config_options = self.config_options_json(Some(value));
        JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({ "configOptions": config_options })),
            error: None,
        }
    }

    /// Gather session state needed for prompt execution (under lock).
    pub fn prepare_prompt_state(
        &mut self,
        params: &Value,
    ) -> (
        String,
        String,
        Vec<String>,
        Option<HashSet<String>>,
        Option<String>,
        i64,
    ) {
        let session_id = params
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if !session_id.is_empty() && !self.sessions.contains_key(&session_id) {
            let _ = self.restore_session_state(&session_id);
        }
        let prompt_text = params
            .get("prompt")
            .and_then(|value| value.as_array())
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|block| {
                        let block_type = block
                            .get("type")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");

                        match block_type {
                            "text" => block
                                .get("text")
                                .and_then(|value| value.as_str())
                                .map(|text| text.to_string()),

                            "image" => {
                                use base64::Engine;

                                let encoded_data = block
                                    .get("data")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or("");

                                let mime_type = block
                                    .get("mimeType")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or("image/png");

                                if encoded_data.trim().is_empty() {
                                    eprintln!("[agy-acp] received an empty image block");
                                    return None;
                                }

                                let extension = match mime_type {
                                    "image/jpeg" | "image/jpg" => "jpg",
                                    "image/webp" => "webp",
                                    "image/gif" => "gif",
                                    "image/bmp" => "bmp",
                                    _ => "png",
                                };

                                let image_bytes =
                                    match base64::engine::general_purpose::STANDARD
                                        .decode(encoded_data)
                                    {
                                        Ok(bytes) => bytes,
                                        Err(error) => {
                                            eprintln!(
                                                "[agy-acp] failed to decode attached image: {}",
                                                error
                                            );
                                            return None;
                                        }
                                    };

                                let image_directory = std::env::temp_dir()
                                    .join("agy-acp")
                                    .join(&session_id);

                                if let Err(error) =
                                    std::fs::create_dir_all(&image_directory)
                                {
                                    eprintln!(
                                        "[agy-acp] failed to create temporary image directory: {}",
                                        error
                                    );
                                    return None;
                                }

                                let image_path = image_directory.join(format!(
                                    "uploaded_media_{}.{}",
                                    Uuid::new_v4(),
                                    extension
                                ));

                                if let Err(error) =
                                    std::fs::write(&image_path, &image_bytes)
                                {
                                    eprintln!(
                                        "[agy-acp] failed to save attached image: {}",
                                        error
                                    );
                                    return None;
                                }

                                let local_path =
                                    image_path.to_string_lossy().to_string();

                                eprintln!(
                                    "[agy-acp] forwarding image through ADDITIONAL_METADATA: {}",
                                    local_path
                                );

                                Some(format!(
                                    "<ADDITIONAL_METADATA>\nThe user has uploaded 1 image(s):\n- {}\n</ADDITIONAL_METADATA>",
                                    local_path
                                ))
                            }
                            "resource_link" => {
                                let raw_uri = block
                                    .get("uri")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or("")
                                    .trim();

                                let name = block
                                    .get("name")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or(raw_uri);

                                if raw_uri.is_empty() {
                                    return None;
                                }

                                let normalized_uri = raw_uri
                                    .replace("file: ///", "file:///")
                                    .replace("file: //", "file://")
                                    .replace("file: /", "file:/")
                                    .replace("A: /", "A:/")
                                    .replace("B: /", "B:/")
                                    .replace("C: /", "C:/")
                                    .replace("D: /", "D:/")
                                    .replace("E: /", "E:/")
                                    .replace("F: /", "F:/")
                                    .replace("G: /", "G:/");

                                let mut local_path = normalized_uri
                                    .strip_prefix("file:///")
                                    .or_else(|| normalized_uri.strip_prefix("file://"))
                                    .or_else(|| normalized_uri.strip_prefix("file:"))
                                    .unwrap_or(&normalized_uri)
                                    .replace("%20", " ");

                                if local_path.starts_with('/') && local_path.len() >= 3 {
                                    let bytes = local_path.as_bytes();

                                    if bytes[2] == b':' {
                                        local_path.remove(0);
                                    }
                                }

                                eprintln!(
                                    "[agy-acp] forwarding attached file: {} -> {}",
                                    name, local_path
                                );

                                Some(format!(
                                    "<attached_file>\nname: {}\npath: {}\nuri: {}\nThe user explicitly attached this local file.\nRead this file from the local filesystem before answering.\nDo not ask the user to provide its path again.\n</attached_file>",
                                    name,
                                    local_path,
                                    normalized_uri
                                ))
                            }

                            "resource" => {
                                let resource = block.get("resource")?;

                                if let Some(text) =
                                    resource.get("text").and_then(|value| value.as_str())
                                {
                                    let uri = resource
                                        .get("uri")
                                        .and_then(|value| value.as_str())
                                        .unwrap_or("");

                                    Some(format!(
                                        "<attached_resource>\nuri: {}\n{}\n</attached_resource>",
                                        uri,
                                        text
                                    ))
                                } else if let Some(uri) =
                                    resource.get("uri").and_then(|value| value.as_str())
                                {
                                    Some(format!(
                                        "<attached_file>\npath: {}\nThe user explicitly attached this local resource.\nRead it before answering.\n</attached_file>",
                                        uri
                                    ))
                                } else {
                                    None
                                }
                            }

                            _ => block
                                .get("text")
                                .and_then(|value| value.as_str())
                                .map(|text| text.to_string()),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();

        let clean_prompt = prompt_text.trim().to_string();

        let snapshot = if self
            .sessions
            .get(&session_id)
            .map(|s| s.conversation_id.is_none())
            .unwrap_or(false)
        {
            Some(self.conversation_snapshot())
        } else {
            None
        };

        let mut args: Vec<String> = Vec::new();
        args.push("--add-dir".to_string());
        args.push(self.working_dir.clone());
        if let Ok(extra) = std::env::var("AGY_EXTRA_ARGS") {
            if let Ok(parsed) = shell_words::split(&extra) {
                args.extend(parsed);
            } else {
                eprintln!("[agy-acp] WARN: failed to parse AGY_EXTRA_ARGS, ignoring");
            }
        }
        if let Some(session) = self.sessions.get(&session_id) {
            if let Some(conv_id) = &session.conversation_id {
                args.push("--conversation".to_string());
                args.push(conv_id.clone());
            }
            if let Some(model_id) = &session.model_id {
                args.push("--model".to_string());
                args.push(model_id.clone());
            }
        }
        args.push("-p".to_string());
        args.push(clean_prompt.clone());

        let initial_conv_id = self
            .sessions
            .get(&session_id)
            .and_then(|s| s.conversation_id.clone());
        let initial_step_idx = self
            .sessions
            .get(&session_id)
            .map(|s| s.last_step_idx)
            .unwrap_or(-1);

        (
            session_id,
            clean_prompt,
            args,
            snapshot,
            initial_conv_id,
            initial_step_idx,
        )
    }
}
