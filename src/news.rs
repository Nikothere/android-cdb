//! What the "What's new" window says the first time a release is run.
//!
//! Written here rather than fetched: it has to be there offline, and in the
//! language the app is in. For a release worth telling about, set [`VERSION`]
//! to it and replace the list; a release that leaves both alone shows nothing
//! to those who have already seen them.

/// The release the list below is about. The config keeps the last one whose
/// window was closed (`Config::seen_news`).
pub const VERSION: &str = "2.3";

/// Each entry: what it is, then a sentence or two about it.
pub fn entries() -> Vec<(String, String)> {
    vec![
        (
            tr!("A wallpaper that moves", "Анимированные обои", "Анімовані шпалери", "Pokretna pozadina"),
            tr!(
                "Choose a GIF as the wallpaper and it plays. The switch for it is next to the picture in Settings, \
                 Appearance. On a phone it starts switched off, to save the battery.",
                "Выберите обоями гифку, и она будет двигаться. Выключатель - рядом с выбором картинки, в настройках, \
                 «Внешний вид». На телефоне он сначала выключен, чтобы беречь батарею.",
                "Виберіть шпалерами гіфку, і вона рухатиметься. Вимикач - поруч із вибором картинки, у налаштуваннях, \
                 «Вигляд». На телефоні він спершу вимкнений, щоб берегти батарею.",
                "Izaberite GIF za pozadinu i on će se pokretati. Prekidač je pored izbora slike, u podešavanjima, \
                 „Izgled”. Na telefonu je na početku isključen, da se čuva baterija."
            ),
        ),
        (
            tr!("Whispers", "Шёпот", "Шепіт", "Šapat"),
            tr!(
                "\"!/whisper @nickname text\" is seen only by whoever you name, and you can name several. It goes straight \
                 to them and never into the group. They need 2.3 as well.",
                "«!/whisper @ник текст» увидит только тот, кого вы назвали; можно назвать нескольких. Текст идёт прямо \
                 к ним, в группу он не попадает. У них тоже должна быть версия 2.3.",
                "«!/whisper @нік текст» побачить лише той, кого ви назвали; можна назвати кількох. Текст іде просто до \
                 них, у групу він не потрапляє. У них теж має бути версія 2.3.",
                "„!/whisper @nadimak tekst” vidi samo onaj koga navedete, a možete da navedete i više njih. Tekst ide \
                 pravo njima i ne prolazi kroz grupu. I oni moraju da imaju verziju 2.3."
            ),
        ),
        (
            tr!("@everyone", "@everyone", "@everyone", "@everyone"),
            tr!(
                "An administrator can ping the whole group at once.",
                "Администратор может упомянуть сразу всю группу.",
                "Адміністратор може згадати одразу всю групу.",
                "Administrator može da pomene celu grupu odjednom."
            ),
        ),
        (
            tr!("Threads", "Ветки", "Гілки", "Niti"),
            tr!(
                "Right-click a message and choose \"Create thread\" to talk about it apart from the chat. A thread is \
                 deleted by itself after 5 hours. Those who have not updated see its messages in the chat, with a tag \
                 in front.",
                "Правая кнопка по сообщению, «Создать ветку» - и его можно обсудить отдельно от чата. Через 5 часов \
                 ветка удаляется сама. Кто не обновился, увидит её сообщения в общем чате, с меткой в начале.",
                "Права кнопка на повідомленні, «Створити гілку» - і його можна обговорити окремо від чату. Через \
                 5 годин гілка видаляється сама. Хто не оновився, побачить її повідомлення в загальному чаті, \
                 з позначкою на початку.",
                "Desni klik na poruku, „Napravi nit”, i o njoj možete da pričate odvojeno od četa. Nit se sama briše \
                 posle 5 sati. Ko nije ažurirao aplikaciju, vidi njene poruke u četu, sa oznakom na početku."
            ),
        ),
        (
            tr!("Wallpaper", "Обои", "Шпалери", "Pozadina"),
            tr!(
                "Settings, Appearance: any picture of yours behind the window, as bright as you like. Only you see it.",
                "Настройки, «Внешний вид»: любая ваша картинка на фоне окна, яркость настраивается. Видите её только вы.",
                "Налаштування, «Вигляд»: будь-яка ваша картинка на тлі вікна, яскравість налаштовується. \
                 Бачите її лише ви.",
                "Podešavanja, „Izgled”: bilo koja vaša slika u pozadini prozora, osvetljenost se podešava. Vidite je samo vi."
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
