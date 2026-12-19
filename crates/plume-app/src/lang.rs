//! 介面語言：`PLUME_LANG`（測試、截圖用）＞設定檔的 `ui.language`＞系統偏好的語言。

use plume_i18n::Lang;

pub(crate) fn resolve(config: Option<Lang>) -> Lang {
    plume_i18n::resolve(config)
}

/// 決定並換上介面語言；回傳換上的語言。
pub(crate) fn apply(config: Option<Lang>) -> Lang {
    let l = resolve(config);
    plume_i18n::set_language(l);
    l
}

/// 介面光線的名稱（晨、午後、夜）。
pub(crate) fn light_name(light: plume_kit::plume_theme::Light) -> String {
    use plume_kit::plume_theme::Light;
    match light {
        Light::Morning => plume_i18n::t!("light-morning"),
        Light::Afternoon => plume_i18n::t!("light-afternoon"),
        Light::Night => plume_i18n::t!("light-night"),
    }
}
