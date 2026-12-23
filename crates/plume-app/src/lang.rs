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

/// 繁體中文的標點要用繁體的字形（「，。：」在格子中間）。
///
/// CoreText 照使用者的語言清單挑中文字形，GPUI 又不告訴它文字是哪一種中文：清單裡沒有繁體中文時，
/// 系統字的標點會是簡體的（靠左下）。在這個程序的參數網域（`NSArgumentDomain`，不寫進偏好設定）
/// 把繁體中文排在最前面。要在畫第一個字之前做。
#[cfg(target_os = "macos")]
pub(crate) fn prefer_glyphs(lang: Lang) {
    use objc2_foundation::{
        NSArgumentDomain, NSArray, NSMutableDictionary, NSString, NSUserDefaults,
    };
    if lang != Lang::ZhTw {
        return;
    }
    const TRADITIONAL: &str = "zh-Hant-TW";
    // 先記下真的清單：「跟著系統」之後還要用。
    let mut list = plume_i18n::system_languages();
    list.retain(|l| l != TRADITIONAL);
    list.insert(0, TRADITIONAL.into());
    let list: Vec<_> = list.iter().map(|l| NSString::from_str(l)).collect();
    let defaults = NSUserDefaults::standardUserDefaults();
    // SAFETY: 常數是 Foundation 的字串；值的型別就是 AppleLanguages 要的（字串的陣列）。
    unsafe {
        let old = defaults.volatileDomainForName(NSArgumentDomain);
        let new = NSMutableDictionary::dictionaryWithDictionary(&old);
        new.insert(
            &*NSString::from_str("AppleLanguages"),
            &*NSArray::from_retained_slice(&list),
        );
        defaults.removeVolatileDomainForName(NSArgumentDomain);
        defaults.setVolatileDomain_forName(&new, NSArgumentDomain);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// 標點換成繁體的字形之後，「跟著系統」看的還是使用者自己的清單。
    #[test]
    fn glyph_language_does_not_change_the_followed_language() {
        let real = plume_i18n::system_languages();
        prefer_glyphs(Lang::ZhTw);
        let first = objc2_foundation::NSLocale::preferredLanguages()
            .iter()
            .next()
            .map(|s| s.to_string());
        assert_eq!(first.as_deref(), Some("zh-Hant-TW"));
        assert_eq!(plume_i18n::system_languages(), real);
    }
}
