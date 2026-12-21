use serde_json::Value;

use super::{AppConfig, ConfigError};
use crate::{
    ocr::{HttpOcrPayloadMode, OcrProviderConfig},
    reasoning::ReasoningWireStyle,
    transport::WsProtocolPreset,
};

/// 发送端从 secret_ref 取值后替换 {{api_key}}。配置中只保存模板。
pub(super) fn validate(config: &AppConfig) -> Result<(), ConfigError> {
    for model in &config.model_profiles {
        let transport = &model.transport;
        for url in transport
            .http_endpoint
            .iter()
            .chain(&transport.http_compat.proxy_url)
        {
            check_url(url)?;
        }
        if let Some(ws) = &transport.ws {
            check_url(&ws.endpoint)?;
            check_headers(&ws.extra_headers)?;
            if let WsProtocolPreset::GenericJson {
                handshake_payload,
                request_template,
                ..
            } = &ws.protocol_preset
            {
                if let Some(payload) = handshake_payload {
                    check_json(payload)?;
                }
                check_json(request_template)?;
            }
        }
        if let ReasoningWireStyle::CustomPatch {
            disabled_patch,
            enabled_patch,
        } = &model.reasoning.wire_style
        {
            check_json(disabled_patch)?;
            check_json(enabled_patch)?;
        }
    }
    for profile in &config.ocr.profiles {
        if let OcrProviderConfig::GenericHttp {
            endpoint,
            headers,
            payload_mode,
            body_template,
            http_compat,
            ..
        } = &profile.provider
        {
            check_url(endpoint)?;
            if let Some(url) = &http_compat.proxy_url {
                check_url(url)?;
            }
            check_headers(headers)?;
            if let (HttpOcrPayloadMode::Base64Json, Some(template)) = (payload_mode, body_template)
            {
                check_json(&serde_json::from_str(template)?)?;
            }
        }
    }
    Ok(())
}

fn check_url(url: &str) -> Result<(), ConfigError> {
    if let Some((_, query)) = url.split_once('?') {
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            let field = if name.eq_ignore_ascii_case("key") {
                "api-key"
            } else {
                &name
            };
            check_field(field, &value)?;
        }
    }
    Ok(())
}

fn check_headers(headers: &[(String, String)]) -> Result<(), ConfigError> {
    for (name, value) in headers {
        check_field(name, value)?;
    }
    Ok(())
}

fn check_json(json: &Value) -> Result<(), ConfigError> {
    match json {
        Value::Array(values) => {
            for item in values {
                check_json(item)?;
            }
        }
        Value::Object(fields) => {
            for (name, value) in fields {
                if let Value::String(text) = value {
                    check_field(name, text)?;
                } else {
                    check_json(value)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_field(name: &str, value: &str) -> Result<(), ConfigError> {
    let name = name.trim().to_ascii_lowercase().replace('_', "-");
    if matches!(
        name.as_str(),
        "authorization"
            | "proxy-authorization"
            | "x-api-key"
            | "api-key"
            | "apikey"
            | "x-goog-api-key"
            | "token"
            | "access-token"
            | "accesstoken"
    ) && !matches!(value, "{{api_key}}" | "Bearer {{api_key}}")
    {
        return Err(ConfigError::InlineCredential(name));
    }
    Ok(())
}
