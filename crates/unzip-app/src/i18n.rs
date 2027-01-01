//! 应用层翻译入口：与核心库共用同一套词条表。

pub use unzip_core::i18n::tr_static as tr;
pub use unzip_core::i18n::{is_english, set_english, tr_done};

#[macro_export]
macro_rules! trf {
    ($fmt:literal $(, $($arg:tt)*)?) => {
        $crate::i18n::tr_done(format!($fmt $(, $($arg)*)?))
    };
}
