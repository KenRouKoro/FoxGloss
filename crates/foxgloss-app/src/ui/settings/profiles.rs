use super::*;
use foxgloss_core::{
    ocr::OcrProviderConfig,
    secrets::{SecretError, SecretStore},
    transport::TransportMode,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq)]
pub(super) enum Status {
    Idle,
    Saved,
    Fetching,
    Testing,
    Success(String),
    Error(String),
}

impl Status {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Fetching | Self::Testing)
    }
}

// 配置表单使用 AppConfig 的 JSON 字段名。正在编辑的 JSON 文本和密钥另存。
#[derive(Clone, Copy)]
pub(super) struct Draft {
    pub(super) app: AppStore,
    pub data: Signal<Value>,
    raw: Signal<BTreeMap<&'static str, String>>,
    pub secret: Signal<Option<String>>,
    loaded: Signal<Option<String>>,
    pub upstream: Signal<Vec<String>>,
    status: Signal<Status>,
}

impl PartialEq for Draft {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
            && self.raw == other.raw
            && self.secret == other.secret
            && self.loaded == other.loaded
            && self.upstream == other.upstream
            && self.status == other.status
    }
}

impl Draft {
    fn new(app: AppStore, data: Value, status: Signal<Status>) -> Self {
        Self {
            app,
            data: signal(data),
            raw: signal(BTreeMap::new()),
            secret: signal(None),
            loaded: signal(None),
            upstream: signal(Vec::new()),
            status,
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
        self.status.set(Status::Idle);
        if matches!(
            path,
            "/provider" | "/transport/http_endpoint" | "/transport/http_compat/proxy_url"
        ) {
            self.upstream.set(Vec::new());
        }
        self.data.update(|v| {
            *v.pointer_mut(path)
                .unwrap_or_else(|| panic!("找不到配置项 {path}")) = value.into()
        });
    }
    pub fn field(self, name: &'static str, path: &'static str) -> View {
        fox::form(
            self.app.text_fn(name),
            fox::field_box(
                fox::field(
                    self.app.text_fn(name),
                    move || self.text(path),
                    move |s| self.put(path, s),
                )
                .label(self.app.text_fn(name)),
            ),
        )
    }
    pub fn optional(self, name: &'static str, path: &'static str) -> View {
        fox::form(
            self.app.text_fn(name),
            fox::field_box(
                fox::field(
                    self.app.text_fn("可选"),
                    move || self.text(path),
                    move |s| self.put(path, (!s.is_empty()).then_some(s)),
                )
                .label(self.app.text_fn(name)),
            ),
        )
    }
    pub fn multi(self, name: &'static str, path: &'static str, height: f32) -> View {
        fox::column()
            .child(fox::label(self.app.text_fn(name)))
            .child(fox::field_box(
                fox::field(
                    self.app.text_fn(name),
                    move || self.text(path),
                    move |s| self.put(path, s),
                )
                .label(self.app.text_fn(name))
                .multiline(true)
                .submit_behavior(SubmitBehavior::Newline)
                .py_2()
                .pr_3()
                .h(px(height)),
            ))
    }
    pub fn json(self, name: &'static str, path: &'static str) -> View {
        fox::column()
            .child(fox::label(self.app.text_fn(name)))
            .child(fox::field_box(
                fox::field(
                    "JSON",
                    move || {
                        self.raw
                            .with(|m| m.get(path).cloned())
                            .unwrap_or_else(|| self.get(path).to_string())
                    },
                    move |s| {
                        self.status.set(Status::Idle);
                        self.raw.update(|m| {
                            m.insert(path, s.into());
                        })
                    },
                )
                .label(self.app.text_fn(name))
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
            self.app.text_fn(name),
            fox::pick(
                self.app.text_fn(name),
                move || {
                    options
                        .iter()
                        .map(|(key, label)| (key.to_string(), self.app.text(label)))
                        .collect()
                },
                move || self.text(path),
                move |v| self.put(path, v),
            ),
        )
    }
    pub fn toggle(self, name: &'static str, path: &'static str) -> nsh_base::ButtonElement {
        fox::toggle(
            self.app.text_fn(name),
            move || self.get(path) == true,
            move || self.put(path, self.get(path) != true),
        )
    }
    pub fn number(self, name: &'static str, path: &'static str, low: u32, high: u32) -> View {
        fox::form(
            self.app.text_fn(name),
            fox::number(
                self.app.text_fn(name),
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
                    app.notice.set(app.text("未找到已保存的密钥，请重新输入"))
                }
                Err(e) => app.notice.set(app.describe(&e)),
            }
        }
        fox::form(
            "API Key",
            fox::field_box(
                fox::masked_field(
                    app.text_fn("保存在系统凭据管理器"),
                    move || self.secret.get().unwrap_or_default(),
                    move |s| {
                        self.status.set(Status::Idle);
                        self.upstream.set(Vec::new());
                        self.secret.set(Some(s.into()));
                    },
                    || true,
                )
                .label("API Key")
                .test_id("api-key"),
            ),
        )
    }
    pub fn has_json_edits(self) -> bool {
        self.raw.with_untracked(|values| !values.is_empty())
    }
    fn value(self) -> Result<Value, String> {
        let mut value = self.data.get_untracked();
        for (path, text) in self.raw.get_untracked() {
            if path.starts_with("/transport/ws/") && value["transport"]["mode"] == "http_sse_only" {
                continue;
            }
            if let Some(field) = value.pointer_mut(path) {
                *field = serde_json::from_str(&text).map_err(|e| {
                    self.app
                        .message("{} 的 {} 格式错误，{}", &[&self.text("/name"), &path, &e])
                })?;
            }
        }
        Ok(value)
    }

    fn model(self) -> Result<ModelProfile, String> {
        let mut model: ModelProfile = serde_json::from_value(self.value()?).map_err(|e| {
            self.app
                .message("模型「{}」配置错误，{}", &[&self.text("/name"), &e])
        })?;
        model.name = model.name.trim().into();
        model.model = model.model.trim().into();
        if model.name.is_empty() {
            return Err(self.app.message("请填写模型「{}」的配置名称", &[&model.id]));
        }
        if model.model.is_empty() {
            return Err(self.app.message("请填写「{}」的模型 ID", &[&model.name]));
        }
        let t = &mut model.transport;
        let has_ws = t.ws.as_ref().is_some_and(|w| !w.endpoint.trim().is_empty());
        if (t.mode == TransportMode::WebSocketOnly
            || (t.mode == TransportMode::AutoWsThenHttp && t.ws.is_some()))
            && !has_ws
        {
            return Err(self
                .app
                .message("请填写「{}」的 WebSocket 端点", &[&model.name]));
        }
        let endpoint = t.http_endpoint.as_deref().unwrap_or_default().trim();
        if (t.mode == TransportMode::HttpSseOnly || !has_ws) && endpoint.is_empty() {
            return Err(self.app.message("请填写「{}」的 HTTP 端点", &[&model.name]));
        }
        t.http_endpoint = (!endpoint.is_empty())
            .then(|| foxgloss_llm::catalog::complete_endpoint(model.provider, endpoint).into());
        Ok(model)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Profiles {
    pub rows: Signal<Vec<Draft>>,
    pub current: Signal<Option<Draft>>,
    app: AppStore,
    owner: Owner,
    status: Signal<Status>,
    reserved: Stored<BTreeSet<String>>,
}

impl Profiles {
    fn new(app: AppStore, items: Value, status: Signal<Status>) -> Self {
        let rows = items
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .map(|value| Draft::new(app, value, status))
            .collect::<Vec<_>>();
        Self {
            status,
            reserved: stored(rows.iter().map(|row| row.id()).collect()),
            current: signal(rows.first().copied()),
            rows: signal(rows),
            app,
            owner: Owner::current(),
        }
    }
    pub fn options(self) -> Vec<(String, String)> {
        self.rows
            .get()
            .iter()
            .map(|row| {
                let name = row.text("/name");
                (
                    row.id(),
                    if name.trim().is_empty() {
                        row.id()
                    } else {
                        name
                    },
                )
            })
            .collect()
    }
    pub fn next_id(self, prefix: &str) -> String {
        // A removed profile can still be on disk until the next full save.
        self.reserved.with(|ids| {
            (1..)
                .map(|i| format!("{prefix}-{i}"))
                .find(|id| ids.insert(id.clone()))
                .unwrap()
        })
    }
    pub fn add(self, value: Value) -> Draft {
        self.status.set(Status::Idle);
        let row = self.owner.run(|| Draft::new(self.app, value, self.status));
        self.rows.update(|rows| rows.push(row));
        self.current.set(Some(row));
        row
    }
    pub fn remove(self, row: Draft) {
        self.status.set(Status::Idle);
        self.rows.update(|rows| rows.retain(|v| *v != row));
        self.current
            .set(self.rows.with_untracked(|rows| rows.first().copied()));
    }
    pub fn pick(self, name: &'static str) -> View {
        view().flex_1().min_w(px(0.)).child(fox::pick(
            self.app.text_fn(name),
            move || self.options(),
            move || self.current.get().map(|row| row.id()).unwrap_or_default(),
            move |id| {
                self.status.set(Status::Idle);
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
) -> Result<String, SecretError> {
    let mut index = 1;
    loop {
        let name = format!("foxgloss-{id}-{index}");
        if !reserved.contains(&name) {
            match store.get(&name) {
                Err(SecretError::NotFound) => return Ok(name),
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        index += 1;
    }
}

fn remove_keys<'a>(
    app: AppStore,
    store: &dyn SecretStore,
    names: impl IntoIterator<Item = &'a String>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for name in names {
        match store.delete(name) {
            Ok(()) | Err(SecretError::NotFound) => {}
            Err(e) => errors.push(app.message("无法清除密钥 {}，{}", &[&name, &app.describe(&e)])),
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(&app.text("、")))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Editor {
    pub app: AppStore,
    pub owner: Owner,
    pub models: Profiles,
    pub agents: Profiles,
    pub ocr: Profiles,
    pub installer: super::ocr::Installer,
    pub default_agent: Signal<Option<String>>,
    pub default_ocr: Signal<String>,
    pub chain: Signal<Vec<String>>,
    pub status: Signal<Status>,
}

impl Editor {
    pub fn new(app: AppStore) -> Self {
        let c = app.config.get_untracked();
        let status = signal(Status::Idle);
        effect(move || {
            if !status.with(Status::busy) {
                app.settings.task.get().cancel();
            }
        });
        Self {
            app,
            owner: Owner::current(),
            models: Profiles::new(app, json!(c.model_profiles), status),
            agents: Profiles::new(app, json!(c.agent_profiles), status),
            ocr: Profiles::new(app, json!(c.ocr.profiles), status),
            installer: super::ocr::Installer::new(),
            default_agent: signal(c.default_agent_profile_id),
            default_ocr: signal(c.ocr.default_profile_id),
            chain: signal(c.ocr.fallback_chain),
            status,
        }
    }

    fn config(self) -> Result<AppConfig, String> {
        let mut config = self.app.config.get_untracked();
        config.model_profiles = self
            .models
            .rows
            .get_untracked()
            .into_iter()
            .map(|d| d.model().inspect_err(|_| self.models.current.set(Some(d))))
            .collect::<Result<_, _>>()?;
        config.agent_profiles = serde_json::from_value(self.agents.values()?)
            .map_err(|e| self.app.message("Agent 配置错误，{}", &[&e]))?;
        config.default_agent_profile_id = self.default_agent.get_untracked();
        config.ocr.profiles = serde_json::from_value(self.ocr.values()?)
            .map_err(|e| self.app.message("OCR 配置错误，{}", &[&e]))?;
        config.ocr.default_profile_id = self.default_ocr.get_untracked();
        config.ocr.fallback_chain = self.chain.get_untracked();
        for a in &config.agent_profiles {
            if !config
                .model_profiles
                .iter()
                .any(|m| m.id == a.model_profile_id)
            {
                return Err(self.app.message("请为 {} 选择模型", &[&a.name]));
            }
        }
        if !config
            .ocr
            .profiles
            .iter()
            .any(|o| o.enabled && o.id == config.ocr.default_profile_id)
        {
            return Err(self.app.text("请选择已启用的默认 OCR 源"));
        }
        config.validate().map_err(|e| self.app.describe(&e))?;
        Ok(config)
    }

    pub fn save(self, only_model: Option<Draft>) -> Result<(), String> {
        // A connection test must not commit or validate unrelated pending edits.
        let mut config = if let Some(row) = only_model {
            let mut saved = self.app.config.get_untracked();
            let model = row.model()?;
            if let Some(old) = saved.model_profiles.iter_mut().find(|m| m.id == model.id) {
                *old = model;
            } else {
                saved.model_profiles.push(model);
            }
            saved.validate().map_err(|e| self.app.describe(&e))?;
            saved
        } else {
            self.config()?
        };
        let store = self.app.services.with(|s| s.secrets.clone());
        let old = self.app.config.with_untracked(secret_names);
        let mut reserved = old.clone();
        let mut changes = Vec::new();
        let rows: BTreeMap<_, _> = only_model
            .map_or_else(|| self.models.rows.get_untracked(), |d| vec![d])
            .into_iter()
            .map(|row| (row.id(), row))
            .collect();
        let models = config.model_profiles.iter_mut().filter_map(|m| {
            let &row = rows.get(&m.id)?;
            Some((row, "/secret_ref", &mut m.secret_ref))
        });
        let sources = only_model
            .is_none()
            .then(|| self.ocr.rows.get_untracked())
            .into_iter()
            .flatten()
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
                    let name = free_name(store.as_ref(), &reserved, &row.id())
                        .map_err(|e| self.app.describe(&e))?;
                    reserved.insert(name.clone());
                    Some(name)
                };
                changes.push((row, path, key, reference.clone()));
            }
        }
        for o in config.ocr.profiles.iter().filter(|o| o.enabled) {
            match &o.provider {
                OcrProviderConfig::PaddleOcrOnnx { performance, .. } => {
                    performance.validate().map_err(|e| self.app.text(e))?;
                }
                OcrProviderConfig::GenericHttp { .. } => {
                    foxgloss_ocr::GenericHttpOcr::new(&o.id, &o.provider, store.clone())
                        .map_err(|e| crate::i18n::detail(self.app.language(), &e))?;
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
                        .ok_or_else(|| self.app.message("请为 {} 选择视觉模型", &[&o.name]))?;
                    foxgloss_ocr::VisionLlmOcr::new(
                        &o.id,
                        model,
                        store.clone(),
                        prompt_override.clone(),
                        *request_bbox_json,
                    )
                    .map_err(|e| crate::i18n::detail(self.app.language(), &e))?;
                }
                _ => {}
            }
        }
        let active = secret_names(&config);
        let mut created = Vec::new();
        let result = (|| {
            for (_, _, key, reference) in &changes {
                if let Some(name) = reference {
                    store.set(name, key).map_err(|e| self.app.describe(&e))?;
                    created.push(name);
                }
            }
            self.app.save(config)
        })();
        if let Err(e) = result {
            remove_keys(self.app, store.as_ref(), created)
                .map_err(|cleanup| self.app.message("{}，{}", &[&e, &cleanup]))?;
            return Err(e);
        }
        for (row, path, key, reference) in changes {
            row.put(path, reference);
            row.loaded.set(Some(key));
        }
        self.app.config.with_untracked(|saved| {
            for model in &saved.model_profiles {
                if let Some(row) = rows.get(&model.id) {
                    row.data.update(|data| {
                        data["name"] = json!(model.name);
                        data["model"] = json!(model.model);
                        data["transport"]["http_endpoint"] = json!(model.transport.http_endpoint);
                    });
                }
            }
        });
        remove_keys(self.app, store.as_ref(), old.difference(&active))
            .map_err(|e| self.app.message("配置已保存，{}", &[&e]))
    }
    pub fn save_message(self) {
        self.app.notice.set(String::new());
        self.status.set(match self.save(None) {
            Ok(()) => Status::Saved,
            Err(e) => Status::Error(e),
        });
    }

    pub fn model_pick(self, row: Draft, path: &'static str, vision: bool) -> View {
        fox::form(
            self.app.text_fn("绑定模型"),
            fox::pick(
                self.app.text_fn("绑定模型"),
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
