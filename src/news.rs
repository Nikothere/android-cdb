//! What the "What's new" window says the first time a release is run.
//!
//! Written here rather than fetched: it has to be there offline, and in the
//! language the app is in. For a release worth telling about, set [`VERSION`]
//! to it and replace the list; a release that leaves both alone shows nothing
//! to those who have already seen them.

/// The release the list below is about. The config keeps the last one whose
/// window was closed (`Config::seen_news`).
pub const VERSION: &str = "1.8";

/// Each entry: what it is, then a sentence or two about it.
pub fn entries() -> Vec<(String, String)> {
    vec![
        (
            tr!("Ukrainian", "Украинский язык", "Українська мова"),
            tr!(
                "The language is chosen at the top of Settings.",
                "Язык выбирается вверху настроек.",
                "Мова вибирається вгорі налаштувань."
            ),
        ),
        (
            tr!("Pings", "Звук упоминаний", "Звук згадок"),
            tr!(
                "The sound now plays only when you are the one pinged. To hear everybody's, \
                 turn off \"Only when it is me\" in Settings.",
                "Звук теперь играет, только когда упоминают вас. Чтобы слышать все упоминания, \
                 выключите в настройках «Только когда упоминают меня».",
                "Звук тепер грає, лише коли згадують вас. Щоб чути всі згадки, вимкніть у \
                 налаштуваннях «Лише коли згадують мене»."
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use crate::update::{CURRENT_VERSION, Version};

    #[test]
    fn the_news_is_not_about_a_release_that_is_not_out() {
        let news = Version::parse(super::VERSION).expect("a version");
        assert!(news <= Version::parse(CURRENT_VERSION).expect("a version"));
        assert!(!super::entries().is_empty());
    }
}
