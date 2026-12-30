//! The chat messages in Russian. `{}` is copied as it is, `{w}` is one of `WORDS`.
const WORDS: [(&str, &str); 10] = [
    ("common", "обычных"),
    ("uncommon", "необычных"),
    ("rare", "редких"),
    ("on", "включена"),
    ("off", "выключена"),
    ("loaded", "загружены"),
    ("not loaded", "не загружены"),
    ("eligible", "подходит"),
    ("blacklisted", "в чёрном списке"),
    ("missing from collection data", "нет в данных коллекции"),
];
const TEXTS: &[(&str, &str)] = &[
    ("Card Fusion menu content reloaded.", "Содержимое меню слияния карт обновлено."),
    ("The server did not confirm registration. Check your collection before trying again.", "Сервер не подтвердил регистрацию. Проверьте коллекцию перед повторной попыткой."),
    ("Card collection data has not loaded. Run fuse again after it loads, or use fuse collection to turn off the check.", "Данные коллекции карт ещё не загружены. Повторите fuse после загрузки или отключите проверку командой fuse collection."),
    ("Could not send the card registration request. Registration stopped.", "Не удалось отправить запрос регистрации карты. Регистрация остановлена."),
    ("Card registration complete.", "Регистрация карт завершена."),
    ("Manual card use detected. Automatic registration stopped.", "Обнаружено ручное использование карты. Автоматическая регистрация остановлена."),
    ("Use fusestop before changing the collection check.", "Перед изменением проверки коллекции остановите слияние командой fusestop."),
    ("Use cardfusion debug 1, 2, or 3.", "Используйте cardfusion debug 1, 2 или 3."),
    ("The fusion blacklist is empty.", "Чёрный список слияния пуст."),
    ("Cards in the fusion blacklist:", "Карты в чёрном списке слияния:"),
    ("The linked item has an invalid ID.", "У предмета в ссылке неверный ID."),
    ("Card registration is already running.", "Регистрация карт уже выполняется."),
    ("Another card operation is already running.", "Другая операция с картами уже выполняется."),
    ("Wait for your character, collection, and inventory to load.", "Дождитесь загрузки персонажа, коллекции и инвентаря."),
    ("Card registration stopped.", "Регистрация карт остановлена."),
    ("The registered card count did not match the request. Registration stopped.", "Количество зарегистрированных карт не совпало с ожидаемым. Регистрация остановлена."),
    ("Use fuse 1 for common, fuse 2 for uncommon, or fuse 3 for rare. Use fuse collection to toggle the collection check.", "Используйте fuse 1 для обычных карт, fuse 2 для необычных или fuse 3 для редких. Команда fuse collection переключает проверку коллекции."),
    ("Waiting for inventory data.", "Ожидание данных инвентаря."),
    ("Waiting for inventory gold data.", "Ожидание данных о золоте в инвентаре."),
    ("Four free inventory slots are required.", "Требуются четыре свободных слота в инвентаре."),
    ("Selected stacks changed during placement.", "Выбранные стопки изменились во время размещения."),
    ("The slot confirmation did not match the request.", "Подтверждение слота не совпало с запросом."),
    ("The server did not confirm the slot clear.", "Сервер не подтвердил очистку слотов."),
    ("Could not close the fusion contract. Re-enter your character.", "Не удалось закрыть стол слияния. Перезайдите персонажем."),
    ("The server did not confirm the result. Check your inventory before restarting.", "Сервер не подтвердил результат. Проверьте инвентарь перед новым запуском."),
    ("The server reports no fusions available for this table.", "По данным сервера, для этого стола больше нет доступных слияний."),
    ("The server returned no confirmed reward.", "Сервер не подтвердил полученную карту."),
    ("The server did not grant the fusion contract.", "Сервер не открыл стол слияния."),
    ("Could not request a fusion contract.", "Не удалось запросить стол слияния."),
    ("Another Random Fusion window opened.", "Открылось другое окно случайного слияния."),
    ("The server rejected opening Random Fusion.", "Сервер отклонил запрос на открытие случайного слияния."),
    ("The server rejected the contract action.", "Сервер отклонил действие со столом слияния."),
    ("The server closed Random Fusion.", "Сервер закрыл стол случайного слияния."),
    ("Random Fusion was opened manually.", "Окно случайного слияния открыто вручную."),
    ("Manual fusion input detected.", "Обнаружено ручное действие слияния."),
    ("The server did not confirm closure. Re-enter your character.", "Сервер не подтвердил закрытие стола. Перезайдите персонажем."),
    ("Random Fusion was closed manually.", "Окно случайного слияния закрыто вручную."),
    ("The server changed the fusion mode or tab.", "Сервер изменил режим или вкладку слияния."),
    ("Waiting for the previous contract to finish.", "Дождитесь завершения предыдущего стола слияния."),
    ("Fusion is already running. Use fusestop to stop it.", "Слияние уже выполняется. Остановить его можно командой fusestop."),
    ("Close the Random Fusion window first.", "Сначала закройте окно случайного слияния."),
    ("Your character has not loaded yet.", "Данные персонажа ещё не загружены."),
    ("Stopped by command.", "Остановлено командой."),
    ("Use cardfusion bl add [item link], cardfusion bl remove [item link], or cardfusion bl list.", "Используйте cardfusion bl add [ссылка на предмет], cardfusion bl remove [ссылка на предмет] или cardfusion bl list."),
    ("Link an item from chat after cardfusion bl add or cardfusion bl remove.", "После cardfusion bl add или cardfusion bl remove вставьте ссылку на предмет из чата."),
    ("No card fragments found.", "Фрагменты карт не найдены."),
    ("Collection check is <font color=\"#f04ff1c\">on</font>. Fusion requires 20 registered copies per card type.", "Проверка коллекции: <font color=\"#f04ff1c\">ВКЛ</font>. Для слияния нужны 20 зарегистрированных копий каждого типа карты."),
    ("Collection check is <font color=\"#FF0000\">off</font>. Fusion can use fragments of unregistered cards.", "Проверка коллекции: <font color=\"#FF0000\">ВЫКЛ</font>. Можно использовать фрагменты незарегистрированных карт."),
    // These have something filled in. The first one that fits counts.
    ("Card {} is already in the fusion blacklist.", "Карта {} уже есть в чёрном списке слияния."),
    ("Card {} is not in the fusion blacklist.", "Карты {} нет в чёрном списке слияния."),
    ("Card {} added to the fusion blacklist.", "Карта {} добавлена в чёрный список слияния."),
    ("Card {} removed from the fusion blacklist.", "Карта {} удалена из чёрного списка слияния."),
    ("Card ID {}.", "ID карты {}."),
    ("Card diagnostic: collection check {w}; data {w}.", "Диагностика карт: проверка коллекции {w}; данные коллекции {w}."),
    ("ID {}: grade={}, amount={}, registered={}, status=registered {}", "ID {}: редкость={}, в инвентаре={}, зарегистрировано={}, статус=зарегистрировано {}"),
    ("ID {}: grade={}, amount={}, registered={}, status={w}", "ID {}: редкость={}, в инвентаре={}, зарегистрировано={}, статус={w}"),
    ("{} more card types omitted.", "Других типов карт не показано: {}."),
    ("The server did not confirm slot {}.", "Сервер не подтвердил размещение карты в слоте {}."),
    ("Fewer than four eligible {w} card types remain.", "Осталось меньше четырёх подходящих типов {w} карт."),
    ("Fusion needs four eligible {w} card types.", "Для слияния нужны четыре подходящих типа {w} карт."),
    ("Starting fusion for {w} cards.", "Запуск слияния {w} карт."),
    ("Fusion of {w} cards completed.", "Слияние {w} карт завершено."),
    ("Not enough gold for {w} fusion (have {}, need {}). Fusion stopped.", "Недостаточно золота для слияния {w} карт (есть {}, нужно {}). Слияние остановлено."),
    ("Gold diagnostic: raw balance={}; displayed balance={}; costs common={} gold, uncommon={} gold, rare={} gold.", "Баланс по данным модуля: {} внутренних единиц ({}); цена — обычные: {}, необычные: {}, редкие: {} золота."),
    ("Could not register {}. The current hotkey is still {}.", "Не удалось назначить сочетание {}. Текущее сочетание клавиш: {}."),
    ("Card Fusion menu hotkey: {}", "Горячая клавиша меню слияния карт: {}."),
    ("Card Fusion menu hotkey set to {}.", "Горячая клавиша меню слияния карт установлена: {}."),
    ("{} / cardfusion menu (open menu), fuse 1 (common), fuse 2 (uncommon), fuse 3 (rare), fuse collection (toggle collection check), cardfusion bl add/remove [item link] (manage fusion blacklist), cardfusion bl list, cardfusion debug [1|2|3|gold], fusestop, cardfusion register.", "{} / cardfusion menu — открыть меню; fuse 1 — обычные, fuse 2 — необычные, fuse 3 — редкие; fuse collection — проверка коллекции; cardfusion bl add/remove [ссылка] — чёрный список; cardfusion bl list — показать список; cardfusion debug — диагностика; fusestop — остановить слияние; cardfusion register — зарегистрировать фрагменты."),
    ("Could not send {}.", "Не удалось отправить запрос слияния."),
    ("Fusion is unavailable. {}", "Слияние недоступно. {}"),
    ("Card diagnostic is unavailable. {}", "Диагностика карт недоступна. {}"),
    ("Collection check is unavailable. {}", "Проверка коллекции недоступна. {}"),
    ("Registration is unavailable. {}", "Регистрация недоступна. {}"),
];

pub fn russian(text: &str) -> String {
    if let Some(reason) = text.strip_prefix("Fusion ended. ") {
        return format!("Слияние завершено. {}", russian(reason));
    }
    TEXTS
        .iter()
        .find_map(|(english, own)| Some(fill(own, &read(english, text)?)))
        .unwrap_or_else(|| text.to_owned())
}
/// A text split at its gaps, and whether each gap is one of `WORDS`.
fn parts(template: &str) -> (Vec<&str>, Vec<bool>) {
    let (mut fixed, mut gaps, mut rest) = (Vec::new(), Vec::new(), template);
    while let Some(at) = rest.find('{') {
        let end = at + rest[at..].find('}').expect("a closed gap");
        fixed.push(&rest[..at]);
        gaps.push(&rest[at..=end] == "{w}");
        rest = &rest[end + 1..];
    }
    fixed.push(rest);
    (fixed, gaps)
}
/// What stands in the gaps, if the text is this one.
fn read(template: &str, text: &str) -> Option<Vec<String>> {
    let (fixed, gaps) = parts(template);
    let mut rest = text.strip_prefix(fixed[0])?;
    let mut found = Vec::new();
    for (at, word) in gaps.into_iter().enumerate() {
        let next = fixed[at + 1];
        let last = at + 2 == fixed.len();
        let end = if last { rest.strip_suffix(next)?.len() } else { rest.find(next)? };
        let value = &rest[..end];
        found.push(if word {
            WORDS.iter().find(|(english, _)| *english == value)?.1.to_owned()
        } else {
            value.to_owned()
        });
        rest = &rest[end + next.len()..];
    }
    rest.is_empty().then_some(found)
}
fn fill(template: &str, values: &[String]) -> String {
    let (fixed, gaps) = parts(template);
    let mut text = fixed[0].to_owned();
    for at in 0..gaps.len() {
        text.push_str(&values[at]);
        text.push_str(fixed[at + 1]);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_fills_the_same_gaps_in_both_languages() {
        for (english, own) in TEXTS {
            // A sent packet's name is left out in Russian.
            if *english != "Could not send {}." {
                assert_eq!(parts(english).1, parts(own).1, "{english}");
            }
        }
    }
    #[test]
    fn texts_are_translated_with_what_is_filled_in() {
        for (english, own) in [
            ("Fusion ended. Stopped by command.", "Слияние завершено. Остановлено командой."),
            ("Fusion ended. The server did not confirm slot 3.", "Слияние завершено. Сервер не подтвердил размещение карты в слоте 3."),
            ("Fusion of uncommon cards completed.", "Слияние необычных карт завершено."),
            ("Card diagnostic: collection check off; data not loaded.", "Диагностика карт: проверка коллекции выключена; данные коллекции не загружены."),
            ("ID 5: grade=2, amount=7, registered=?, status=eligible", "ID 5: редкость=2, в инвентаре=7, зарегистрировано=?, статус=подходит"),
            ("ID 5: grade=2, amount=7, registered=3, status=registered 3/20", "ID 5: редкость=2, в инвентаре=7, зарегистрировано=3, статус=зарегистрировано 3/20"),
            ("Not enough gold for rare fusion (have 1,234g 05s 06c, need 5,000g 00s 00c). Fusion stopped.", "Недостаточно золота для слияния редких карт (есть 1,234g 05s 06c, нужно 5,000g 00s 00c). Слияние остановлено."),
            ("Card Fusion menu hotkey set to Alt+F7.", "Горячая клавиша меню слияния карт установлена: Alt+F7."),
            ("Could not send the card registration request. Registration stopped.", "Не удалось отправить запрос регистрации карты. Регистрация остановлена."),
            ("Something new", "Something new"),
        ] {
            assert_eq!(russian(english), own);
        }
    }
}
