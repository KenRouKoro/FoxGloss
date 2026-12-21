use super::*;
use foxgloss_core::{
    ocr::OcrProviderConfig,
    secrets::{SecretError, SecretStore},
    transport::TransportMode,
};
use std::collections::{BTreeMap, BTreeSet};

// 配置表单使用 AppConfig 的 JSON 字段名。正在编辑的 JSON 文本和密钥另存。
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Draft {
    pub data: Signal<Value>,
    raw: Signal<BTreeMap<&'static str, String>>,
    secret: Signal<Option<String>>,
    loaded: Signal<Option<String>>,
}

impl Draft {
    fn new(data: Value) -> Self {
        Self {
            data: signal(data),
            raw: signal(BTreeMap::new()),
            secret: signal(None),
            loaded: signal(None),
        }
    }
    pub fn get(self, path: &str) -> Value {
        self.data
            .with(|v| v.pointer(path).cloned().unwrap_or(Value::Null))
    }
    pub fn text(self, path: &str) -> String {
        self.get(path).as_str().unwrap_or_default().to_string()
    }
    pub fn id(self) -> String {
        self.text("/id")
    }
    pub fn put(self, path: &str, value: impl Into<Value>) {
        self.data.update(|v| {
            *v.pointer_mut(path)
                .unwrap_or_else(|| panic!("找不到配置项 {path}")) = value.into()
        });
    }
    pub fn field(self, name: &'static str, path: &'static str) -> View {
        fox::form(
            name,
            fox::field_box(
                fox::field(name, move || self.text(path), move |s| self.put(path, s)).label(name),
            ),
        )
    }
    pub fn optional(self, name: &'static str, path: &'static str) -> View {
        fox::form(
            name,
            fox::field_box(
                fox::field(
                    "可选",
                    move || self.text(path),
                    move |s| self.put(path, (!s.is_empty()).then_some(s)),
                )
                .label(name),
            ),
        )
    }
    pub fn multi(self, name: &'static str, path: &'static str, height: f32) -> View {
        fox::column().child(fox::label(name)).child(fox::field_box(
            fox::field(name, move || self.text(path), move |s| self.put(path, s))
                .label(name)
                .multiline(true)
                .submit_behavior(SubmitBehavior::Newline)
                .py_2()
                .pr_3()
                .h(px(height)),
        ))
    }
    pub fn json(self, name: &'static str, path: &'static str) -> View {
        fox::column().child(fox::label(name)).child(fox::field_box(
            fox::field(
                "JSON",
                move || {
                    self.raw
                        .with(|m| m.get(path).cloned())
                        .unwrap_or_else(|| self.get(path).to_string())
                },
                move |s| {
                    self.raw.update(|m| {
                        m.insert(path, s.into());
                    })
                },
            )
            .label(name)
            .font_family(fox::MONO)
            .multiline(true)
            .submit_behavior(SubmitBehavior::Newline)
            .py_2()
            .pr_3()
            .h(px(60.)),
        ))
    }
    pub fn choose(
        self,
        name: &'static str,
        path: &'static str,
        options: &'static [(&'static str, &'static str)],
    ) -> View {
        fox::form(
            name,
            fox::choose(
                name,
                options,
                move || self.text(path),
                move |v| self.put(path, v),
            ),
        )
    }
    pub fn toggle(self, name: &'static str, path: &'static str) -> nsh_base::ButtonElement {
        fox::toggle(
            name,
            move || self.get(path) == true,
            move || self.put(path, self.get(path) != true),
        )
    }
    pub fn number(self, name: &'static str, path: &'static str, low: u32, high: u32) -> View {
        fox::form(
            name,
            fox::number(
                name,
                move || (low, high, 1),
                move || self.get(path).as_u64().unwrap_or_default() as u32,
                move |v| self.put(path, v),
            ),
        )
    }
    pub fn key(self, app: AppStore, path: &'static str) -> View {
        if self.secret.get_untracked().is_none() {
            let reference = self.text(path);
            let result = if reference.is_empty() {
                Ok(String::new())
            } else {
                app.services.with(|s| s.secrets.get(&reference))
            };
            match result {
                Ok(k) => {
                    self.loaded.set(Some(k.clone()));
                    self.secret.set(Some(k));
                }
                Err(SecretError::NotFound) => {
                    app.notice.set("未找到已保存的密钥，请重新输入".into())
                }
                Err(e) => app.notice.set(e.to_string()),
            }
        }
        fox::form(
            "API Key",
            fox::field_box(
                fox::masked_field(
                    "保存在系统凭据管理器",
                    move || self.secret.get().unwrap_or_default(),
                    move |s| self.secret.set(Some(s.into())),
                    || true,
                )
                .label("API Key")
                .test_id("api-key"),
            ),
        )
    }
    fn value(self) -> Result<Value, String> {
        let mut value = self.data.get_untracked();
        for (path, text) in self.raw.get_untracked() {
            if let Some(field) = value.pointer_mut(path) {
                *field = serde_json::from_str(&text)
                    .map_err(|e| format!("{} 的 {path} 格式错误，{e}", self.text("/name")))?;
            }
        }
        Ok(value)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Profiles {
    pub rows: Signal<Vec<Draft>>,
    pub current: Signal<Option<Draft>>,
    owner: Owner,
}

impl Profiles {
    fn new(items: Value) -> Self {
        let rows = items
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .map(Draft::new)
            .collect::<Vec<_>>();
        Self {
            current: signal(rows.first().copied()),
            rows: signal(rows),
            owner: Owner::current(),
        }
    }
    pub fn options(self) -> Vec<(String, String)> {
        self.rows
            .get()
            .iter()
            .map(|row| (row.id(), row.text("/name")))
            .collect()
    }
    pub fn next_id(self, prefix: &str) -> String {
        let ids = self.options();
        let i = (1..)
            .find(|i| !ids.iter().any(|(id, _)| id == &format!("{prefix}-{i}")))
            .unwrap();
        format!("{prefix}-{i}")
    }
    pub fn add(self, value: Value) -> Draft {
        let row = self.owner.run(|| Draft::new(value));
        self.rows.update(|rows| rows.push(row));
        self.current.set(Some(row));
        row
    }
    pub fn remove(self, row: Draft) {
        self.rows.update(|rows| rows.retain(|v| *v != row));
        self.current
            .set(self.rows.with_untracked(|rows| rows.first().copied()));
    }
    pub fn pick(self, name: &'static str) -> View {
        view().flex_1().min_w(px(0.)).child(fox::pick(
            name,
            move || self.options(),
            move || self.current.get().map(|row| row.id()).unwrap_or_default(),
            move |id| {
                self.current.set(
                    self.rows
                        .get_untracked()
                        .into_iter()
                        .find(|row| row.id() == id),
                )
            },
        ))
    }
    pub fn form(self, build: impl Fn(Draft) -> View + 'static) -> impl IntoElement {
        dynamic(move || self.current.get().map(|row| untracked(|| build(row))))
    }
    fn values(self) -> Result<Value, String> {
        self.rows
            .get_untracked()
            .into_iter()
            .map(Draft::value)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }
}

fn secret_names(config: &AppConfig) -> BTreeSet<String> {
    let models = config
        .model_profiles
        .iter()
        .filter_map(|m| m.secret_ref.clone());
    let sources = config
        .ocr
        .profiles
        .iter()
        .filter_map(|o| match &o.provider {
            OcrProviderConfig::GenericHttp { secret_ref, .. } => secret_ref.clone(),
            _ => None,
        });
    models.chain(sources).collect()
}

fn free_name(
    store: &dyn SecretStore,
    reserved: &BTreeSet<String>,
    id: &str,
) -> Result<String, String> {
    let mut index = 1;
    loop {
        let name = format!("foxgloss-{id}-{index}");
        if !reserved.contains(&name) {
            match store.get(&name) {
                Err(SecretError::NotFound) => return Ok(name),
                Err(e) => return Err(e.to_string()),
                Ok(_) => {}
            }
        }
        index += 1;
    }
}

fn remove_keys<'a>(
    store: &dyn SecretStore,
    names: impl IntoIterator<Item = &'a String>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for name in names {
        match store.delete(name) {
            Ok(()) | Err(SecretError::NotFound) => {}
            Err(e) => errors.push(format!("无法清除密钥 {name}，{e}")),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("，"))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Editor {
    pub app: AppStore,
    pub owner: Owner,
    pub models: Profiles,
    pub agents: Profiles,
    pub ocr: Profiles,
    pub default_agent: Signal<Option<String>>,
    pub default_ocr: Signal<String>,
    pub chain: Signal<Vec<String>>,
    pub test: Signal<String>,
}

impl Editor {
    pub fn new(app: AppStore) -> Self {
        let c = app.config.get_untracked();
        Self {
            app,
            owner: Owner::current(),
            models: Profiles::new(json!(c.model_profiles)),
            agents: Profiles::new(json!(c.agent_profiles)),
            ocr: Profiles::new(json!(c.ocr.profiles)),
            default_agent: signal(c.default_agent_profile_id),
            default_ocr: signal(c.ocr.default_profile_id),
            chain: signal(c.ocr.fallback_chain),
            test: signal(String::new()),
        }
    }

    fn config(self) -> Result<AppConfig, String> {
        let mut config = self.app.config.get_untracked();
        config.model_profiles = serde_json::from_value(self.models.values()?)
            .map_err(|e| format!("模型配置错误，{e}"))?;
        config.agent_profiles = serde_json::from_value(self.agents.values()?)
            .map_err(|e| format!("Agent 配置错误，{e}"))?;
        config.default_agent_profile_id = self.default_agent.get_untracked();
        config.ocr.profiles =
            serde_json::from_value(self.ocr.values()?).map_err(|e| format!("OCR 配置错误，{e}"))?;
        config.ocr.default_profile_id = self.default_ocr.get_untracked();
        config.ocr.fallback_chain = self.chain.get_untracked();
        for m in &config.model_profiles {
            if m.name.trim().is_empty() || m.model.trim().is_empty() {
                return Err("请填写模型名称和模型 ID".into());
            }
            let transport = &m.transport;
            let has_ws = transport
                .ws
                .as_ref()
                .is_some_and(|w| !w.endpoint.trim().is_empty());
            let has_http = transport
                .http_endpoint
                .as_ref()
                .is_some_and(|url| !url.trim().is_empty());
            if (transport.mode == TransportMode::WebSocketOnly
                || (transport.mode == TransportMode::AutoWsThenHttp && transport.ws.is_some()))
                && !has_ws
            {
                return Err(format!("请填写 {} 的 WebSocket 端点", m.name));
            }
            if (transport.mode == TransportMode::HttpSseOnly || !has_ws) && !has_http {
                return Err(format!("请填写 {} 的 HTTP 端点", m.name));
            }
        }
        for a in &config.agent_profiles {
            if !config
                .model_profiles
                .iter()
                .any(|m| m.id == a.model_profile_id)
            {
                return Err(format!("请为 {} 选择模型", a.name));
            }
        }
        if !config
            .ocr
            .profiles
            .iter()
            .any(|o| o.enabled && o.id == config.ocr.default_profile_id)
        {
            return Err("请选择已启用的默认 OCR 源".into());
        }
        config.validate().map_err(|e| e.to_string())?;
        Ok(config)
    }

    pub fn save(self) -> Result<(), String> {
        let mut config = self.config()?;
        let store = self.app.services.with(|s| s.secrets.clone());
        let old = self.app.config.with_untracked(secret_names);
        let mut reserved = old.clone();
        let mut changes = Vec::new();
        let models = self
            .models
            .rows
            .get_untracked()
            .into_iter()
            .zip(&mut config.model_profiles)
            .map(|(row, m)| (row, "/secret_ref", &mut m.secret_ref));
        let sources = self
            .ocr
            .rows
            .get_untracked()
            .into_iter()
            .zip(&mut config.ocr.profiles)
            .filter_map(|(row, o)| match &mut o.provider {
                OcrProviderConfig::GenericHttp { secret_ref, .. } => {
                    Some((row, "/provider/secret_ref", secret_ref))
                }
                _ => None,
            });
        // 新值单独写入。配置文件替换成功前，旧文件引用的密钥保持可用。
        for (row, path, reference) in models.chain(sources) {
            if let Some(key) = row.secret.get_untracked()
                && row.loaded.get_untracked().as_ref() != Some(&key)
            {
                *reference = if key.is_empty() {
                    None
                } else {
                    let name = free_name(store.as_ref(), &reserved, &row.id())?;
                    reserved.insert(name.clone());
                    Some(name)
                };
                changes.push((row, path, key, reference.clone()));
            }
        }
        for o in config.ocr.profiles.iter().filter(|o| o.enabled) {
            match &o.provider {
                OcrProviderConfig::GenericHttp { .. } => {
                    foxgloss_ocr::GenericHttpOcr::new(&o.id, &o.provider, store.clone())?;
                }
                OcrProviderConfig::VisionLlm {
                    model_profile_id,
                    prompt_override,
                    request_bbox_json,
                } => {
                    let model = config
                        .model_profiles
                        .iter()
                        .find(|m| &m.id == model_profile_id)
                        .ok_or_else(|| format!("请为 {} 选择视觉模型", o.name))?;
                    foxgloss_ocr::VisionLlmOcr::new(
                        &o.id,
                        model,
                        store.clone(),
                        prompt_override.clone(),
                        *request_bbox_json,
                    )?;
                }
                _ => {}
            }
        }
        let active = secret_names(&config);
        let mut created = Vec::new();
        let result = (|| {
            for (_, _, key, reference) in &changes {
                if let Some(name) = reference {
                    store.set(name, key).map_err(|e| e.to_string())?;
                    created.push(name);
                }
            }
            self.app.save(config)
        })();
        if let Err(e) = result {
            remove_keys(store.as_ref(), created).map_err(|cleanup| format!("{e}，{cleanup}"))?;
            return Err(e);
        }
        for (row, path, key, reference) in changes {
            row.put(path, reference);
            row.loaded.set(Some(key));
        }
        remove_keys(store.as_ref(), old.difference(&active)).map_err(|e| format!("配置已保存，{e}"))
    }
    pub fn save_message(self) {
        self.app.notice.set(match self.save() {
            Ok(()) => "已保存".into(),
            Err(e) => e,
        });
    }

    pub fn model_pick(self, row: Draft, path: &'static str, vision: bool) -> View {
        fox::form(
            "绑定模型",
            fox::pick(
                "绑定模型",
                move || {
                    self.models
                        .rows
                        .get()
                        .iter()
                        .filter(|m| !vision || m.get("/supports_vision") == true)
                        .map(|m| (m.id(), m.text("/name")))
                        .collect()
                },
                move || row.text(path),
                move |id| row.put(path, id),
            ),
        )
    }
}
