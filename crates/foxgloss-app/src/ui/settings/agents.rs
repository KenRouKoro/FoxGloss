use super::*;
use foxgloss_core::translation::BatchPolicy;

fn glossary(d: Draft) -> View {
    let len = computed(move || d.data.with(|v| v["glossary"].as_array().unwrap().len()));
    let term = move |i: usize, key: &'static str, title| {
        fox::field_box(
            fox::field(
                title,
                move || {
                    d.data.with(|v| {
                        v["glossary"][i][key]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned()
                    })
                },
                move |s| d.data.update(|v| v["glossary"][i][key] = json!(s)),
            )
            .label(title),
        )
        .flex_1()
    };
    fox::column()
        .child(
            fox::row()
                .child(fox::label("术语表").flex_1())
                .child(fox::btn("添加术语", move || {
                    d.data.update(|v| {
                        v["glossary"].as_array_mut().unwrap().push(
                            json!({"source":"","target":"","case_sensitive":false,"note":null}),
                        );
                    })
                })),
        )
        .child(dynamic(move || {
            let mut list = fox::column();
            for i in 0..len.get() {
                list = list.child(
                    fox::row()
                        .child(term(i, "source", "原词"))
                        .child(term(i, "target", "译名"))
                        .child(
                            fox::toggle(
                                "大小写",
                                move || d.data.with(|v| v["glossary"][i]["case_sensitive"] == true),
                                move || {
                                    d.data.update(|v| {
                                        v["glossary"][i]["case_sensitive"] =
                                            json!(v["glossary"][i]["case_sensitive"] != true)
                                    })
                                },
                            )
                            .w(px(110.)),
                        )
                        .child(tool(Icon::Trash, "删除术语", move || {
                            d.data.update(|v| {
                                v["glossary"].as_array_mut().unwrap().remove(i);
                            })
                        })),
                );
            }
            list
        }))
}

fn agent_form(editor: Editor, d: Draft) -> View {
    let default = move || editor.default_agent.get() == Some(d.id());
    let override_mode = fox::choose(
        "推理覆盖",
        &[
            ("", "跟随模型"),
            ("inherit", "服务端默认"),
            ("disabled", "非推理"),
            ("enabled", "开启推理"),
        ],
        move || d.text("/reasoning_override"),
        move |s| d.put("/reasoning_override", (!s.is_empty()).then_some(s)),
    );
    let make_default = fox::btn(
        move || {
            if default() {
                "默认 Agent"
            } else {
                "设为默认"
            }
        },
        move || editor.default_agent.set(Some(d.id())),
    )
    .disabled(default);
    let batch = fox::inset_group()
        .child(fox::label("批量与上下文"))
        .child(d.choose(
            "批量方式",
            "/batch_policy/execution_mode",
            &[
                ("single_prompt_packed", "合并请求"),
                ("parallel_chunks", "分块并发"),
            ],
        ))
        .child(
            fox::row()
                .child(d.number("每块条数", "/batch_policy/max_items_per_chunk", 1, 10000))
                .child(d.number("每块字符", "/batch_policy/max_chars_per_chunk", 1, 1000000))
                .child(d.number("并发数", "/batch_policy/max_concurrency", 1, 128)),
        )
        .child(d.toggle(
            "预提取上下文关键词（二期）",
            "/batch_policy/enable_keyword_prepass",
        ));
    fox::column()
        .gap_3()
        .child(
            fox::row()
                .child(d.field("Agent 名称", "/name"))
                .child(editor.model_pick(d, "/model_profile_id", false)),
        )
        .child(
            fox::row()
                .child(fox::form("推理覆盖", override_mode))
                .child(make_default),
        )
        .child(d.multi("提示词模板", "/prompt_template", 92.))
        .child(fox::sub("可用变量   {{source_lang}}   {{target_lang}}"))
        .child(glossary(d))
        .child(batch)
}

pub(super) fn agents(editor: Editor) -> View {
    let agents = editor.agents;
    let add = fox::btn("新增 Agent", move || {
        let id = agents.next_id("agent");
        let model = editor
            .models
            .current
            .get_untracked()
            .map(|m| m.id())
            .unwrap_or_default();
        agents.add(json!(AgentProfile {
            id: id.clone(),
            name: "新 Agent".into(),
            model_profile_id: model,
            reasoning_override: None,
            prompt_template: "将 {{source_lang}} 翻译成 {{target_lang}}，保留原意和格式。".into(),
            glossary: Vec::new(),
            batch_policy: BatchPolicy::default()
        }));
        if editor.default_agent.get_untracked().is_none() {
            editor.default_agent.set(Some(id));
        }
    });
    let remove = fox::btn("删除 Agent", move || {
        if let Some(row) = agents.current.get_untracked() {
            agents.remove(row);
            if editor.default_agent.get_untracked() == Some(row.id()) {
                editor
                    .default_agent
                    .set(agents.current.get_untracked().map(|a| a.id()));
            }
        }
    })
    .disabled(move || agents.current.get().is_none());
    fox::column()
        .gap_3()
        .child(
            fox::row()
                .child(agents.pick("Agent 配置"))
                .child(add)
                .child(remove),
        )
        .child(agents.form(move |d| agent_form(editor, d)))
}
