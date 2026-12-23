pub(super) fn get(source: &str) -> &str {
    match source {
        "内存密钥库的锁已损坏" => "内存密钥库不可用",
        "配置已保存，{}" => "设置已保存，{}",
        "保存在系统凭据管理器" => "保存在 Windows 凭据管理器",
        "服务端取消了生成" => "服务端已取消生成",
        _ => source,
    }
}
