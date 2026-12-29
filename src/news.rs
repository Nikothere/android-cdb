//! What the "What's new" window says the first time a release is run.
//!
//! Written here rather than fetched: it has to be there offline, and in the
//! language the app is in. For a release worth telling about, set [`VERSION`]
//! to it and replace the list; a release that leaves both alone shows nothing
//! to those who have already seen them.

/// The release the list below is about. The config keeps the last one whose
/// window was closed (`Config::seen_news`).
pub const VERSION: &str = "2.0";

/// Each entry: what it is, then a sentence or two about it.
pub fn entries() -> Vec<(String, String)> {
    vec![
        (
            tr!("Photos", "Фото", "Фото", "Fotografije"),
            tr!(
                "The picture button beside the message box offers the photos on this phone and the one on \
                 the clipboard. It is there once the root administrator has allowed photos in the group.",
                "Кнопка с картинкой рядом с полем ввода: фото с телефона или из буфера обмена. Она появляется, \
                 когда главный администратор разрешит фото в группе.",
                "Кнопка з картинкою біля поля введення: фото з телефону або з буфера обміну. Вона з'являється, \
                 коли головний адміністратор дозволить фото в групі.",
                "Dugme sa slikom pored polja za poruku: fotografija sa telefona ili iz ostave. Pojavljuje se kad \
                 glavni administrator dozvoli fotografije u grupi."
            ),
        ),
        (
            tr!("Hidden nickname", "Скрытый ник", "Прихований нік", "Skriveni nadimak"),
            tr!(
                "Set at the top of Settings. Your nickname turns into it when somebody taps it.",
                "Задаётся в самом верху настроек. Ваш ник меняется на него, когда на ник нажимают.",
                "Задається на самому верху налаштувань. Ваш нік змінюється на нього, коли на нік натискають.",
                "Podešava se na samom vrhu podešavanja. Vaš nadimak se pretvara u njega kad ga neko dodirne."
            ),
        ),
        (
            tr!("Serbian", "Сербский язык", "Сербська мова", "Srpski jezik"),
            tr!(
                "The language is chosen near the top of Settings.",
                "Язык выбирается вверху настроек.",
                "Мова вибирається вгорі налаштувань.",
                "Jezik se bira pri vrhu podešavanja."
            ),
        ),
        (
            tr!("Updates for everybody", "Обновление для всех", "Оновлення для всіх", "Ažuriranje za sve"),
            tr!(
                "The root administrator can now have everybody updated at once. The chat counts down ten \
                 seconds first; Android then closes the app, so open it again.",
                "Главный администратор теперь может обновить всех сразу. Сначала в чате идёт отсчёт десяти \
                 секунд, потом Android закроет приложение: откройте его снова.",
                "Головний адміністратор тепер може оновити всіх одразу. Спершу в чаті йде відлік десяти \
                 секунд, потім Android закриє застосунок: відкрийте його знову.",
                "Glavni administrator sada može da ažurira sve odjednom. U četu prvo ide odbrojavanje od deset \
                 sekundi, zatim Android zatvara aplikaciju: ponovo je otvorite."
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
