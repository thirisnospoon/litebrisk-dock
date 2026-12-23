//! The pages of Windows' settings the search finds, by the addresses Microsoft documents
//! (`ms-settings:`). The words are what people call them, in English, Russian and Ukrainian:
//! Windows has no documented way to ask for its own.

use domain::launchpad::rank;

/// The program whose icon stands for a page.
pub(super) const SETTINGS_APP: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!\
     microsoft.windows.immersivecontrolpanel";

/// The most pages one search shows.
const MOST: usize = 6;
/// A shorter query would find a page for nearly every letter.
const SHORTEST: usize = 3;

pub(super) struct Page {
    pub(super) address: &'static str,
    pub(super) name: &'static str,
    /// In lower case, apart by commas.
    words: &'static str,
}

const fn page(address: &'static str, name: &'static str, words: &'static str) -> Page {
    Page {
        address,
        name,
        words,
    }
}

static PAGES: [Page; 38] = [
    page(
        "ms-settings:display",
        "Display settings",
        "screen, monitor, resolution, scale, экран, монитор, разрешение экрана, масштаб, екран, роздільна здатність",
    ),
    page(
        "ms-settings:nightlight",
        "Night light",
        "blue light, ночной свет, нічне світло",
    ),
    page(
        "ms-settings:sound",
        "Sound settings",
        "audio, volume, speakers, microphone, звук, громкость, микрофон, динамики, гучність, мікрофон",
    ),
    page(
        "ms-settings:notifications",
        "Notifications",
        "do not disturb, focus, уведомления, не беспокоить, сповіщення, не турбувати",
    ),
    page(
        "ms-settings:powersleep",
        "Power and sleep",
        "battery, energy, питание, сон, спящий режим, батарея, живлення, сплячий режим",
    ),
    page(
        "ms-settings:storagesense",
        "Storage",
        "disk space, cleanup, память, хранилище, место на диске, очистка, сховище, місце на диску",
    ),
    page(
        "ms-settings:multitasking",
        "Multitasking",
        "snap, desktops, многозадачность, рабочие столы, багатозадачність",
    ),
    page(
        "ms-settings:clipboard",
        "Clipboard",
        "буфер обмена, буфер обміну",
    ),
    page(
        "ms-settings:about",
        "About this PC",
        "system, specifications, name, version, о системе, характеристики, имя компьютера, про систему",
    ),
    page(
        "ms-settings:bluetooth",
        "Bluetooth and devices",
        "headphones, блютуз, устройства, наушники, пристрої, навушники",
    ),
    page(
        "ms-settings:printers",
        "Printers and scanners",
        "принтеры, сканеры, печать, принтери, друк",
    ),
    page(
        "ms-settings:mousetouchpad",
        "Mouse",
        "pointer, cursor, мышь, курсор, указатель, миша, вказівник",
    ),
    page(
        "ms-settings:devices-touchpad",
        "Touchpad",
        "gestures, тачпад, жесты, сенсорная панель, жести, сенсорна панель",
    ),
    page(
        "ms-settings:typing",
        "Typing",
        "keyboard, ввод, клавиатура, введення, клавіатура",
    ),
    page(
        "ms-settings:autoplay",
        "AutoPlay",
        "автозапуск носителей, автовідтворення",
    ),
    page(
        "ms-settings:network-status",
        "Network and internet",
        "сеть, интернет, мережа, інтернет",
    ),
    page(
        "ms-settings:network-wifi",
        "Wi-Fi settings",
        "wifi, wireless, вайфай, беспроводная сеть, бездротова мережа",
    ),
    page("ms-settings:network-vpn", "VPN", "впн"),
    page("ms-settings:network-proxy", "Proxy", "прокси, проксі"),
    page(
        "ms-settings:network-mobilehotspot",
        "Mobile hotspot",
        "хот-спот, точка доступа, раздача интернета, точка доступу",
    ),
    page(
        "ms-settings:network-airplanemode",
        "Airplane mode",
        "режим полёта, режим полета, режим польоту",
    ),
    page(
        "ms-settings:personalization-background",
        "Background",
        "wallpaper, обои, фон, шпалери, тло",
    ),
    page(
        "ms-settings:personalization-colors",
        "Colors",
        "dark mode, light, theme, accent, цвета, тёмная тема, темная тема, кольори, темна тема",
    ),
    page(
        "ms-settings:themes",
        "Themes",
        "темы, оформление, теми, оформлення",
    ),
    page(
        "ms-settings:lockscreen",
        "Lock screen",
        "экран блокировки, екран блокування",
    ),
    page(
        "ms-settings:appsfeatures",
        "Installed apps",
        "uninstall, remove programs, удаление программ, приложения, установленные, видалення програм, програми",
    ),
    page(
        "ms-settings:defaultapps",
        "Default apps",
        "browser, программы по умолчанию, браузер, програми за замовчуванням",
    ),
    page(
        "ms-settings:startupapps",
        "Startup apps",
        "autostart, автозагрузка, автозапуск, автозавантаження",
    ),
    page(
        "ms-settings:yourinfo",
        "Your account",
        "profile, picture, учётная запись, учетная запись, аккаунт, обліковий запис",
    ),
    page(
        "ms-settings:signinoptions",
        "Sign-in options",
        "password, pin, fingerprint, face, пароль, пин-код, отпечаток, вход, пін-код, відбиток",
    ),
    page(
        "ms-settings:dateandtime",
        "Date and time",
        "clock, дата и время, часы, часовой пояс, дата й час, годинник",
    ),
    page(
        "ms-settings:regionlanguage",
        "Language and region",
        "layout, язык, раскладка, регион, мова, розкладка, регіон",
    ),
    page(
        "ms-settings:easeofaccess-textsize",
        "Text size",
        "размер текста, шрифт, розмір тексту",
    ),
    page(
        "ms-settings:gaming-gamemode",
        "Game mode",
        "игровой режим, игры, ігровий режим",
    ),
    page(
        "ms-settings:privacy",
        "Privacy and security",
        "permissions, конфиденциальность, безопасность, разрешения, приватність, безпека",
    ),
    page(
        "ms-settings:windowsdefender",
        "Windows Security",
        "antivirus, firewall, антивирус, брандмауэр, антивірус",
    ),
    page(
        "ms-settings:windowsupdate",
        "Windows Update",
        "обновления, оновлення",
    ),
    page(
        "ms-settings:recovery",
        "Recovery",
        "reset, восстановление, сброс, відновлення",
    ),
];

/// The pages a query finds, best first.
pub(super) fn find(query: &str) -> Vec<&'static Page> {
    let query = query.trim().to_lowercase();
    if query.chars().count() < SHORTEST {
        return Vec::new();
    }
    let mut found: Vec<(u32, &Page)> = PAGES
        .iter()
        .filter_map(|page| {
            let by_word = page.words.split(',').filter_map(|word| {
                // After any page found by its name.
                rank(word.trim(), &query).map(|rank| rank + 3)
            });
            let best = by_word
                .chain(rank(&page.name.to_lowercase(), &query))
                .min()?;
            Some((best, page))
        })
        .collect();
    found.sort_by_key(|(rank, page)| (*rank, page.name));
    found.into_iter().map(|(_, page)| page).take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(query: &str) -> Option<&'static str> {
        find(query).first().map(|page| page.name)
    }

    #[test]
    fn pages_are_found_by_what_people_call_them() {
        assert_eq!(first("display"), Some("Display settings"));
        assert_eq!(first("Обои"), Some("Background"));
        assert_eq!(first("автозагр"), Some("Startup apps"));
        assert_eq!(first("оновлення"), Some("Windows Update"));
        assert_eq!(first("dark mode"), Some("Colors"));
    }

    #[test]
    fn a_letter_or_two_finds_none() {
        assert!(find("s").is_empty() && find("so").is_empty());
        assert!(find("  ").is_empty() && find("telegram").is_empty());
        assert!(find("the").len() <= MOST);
    }

    #[test]
    fn every_page_is_listed_once_in_the_form_the_search_needs() {
        for (at, page) in PAGES.iter().enumerate() {
            assert!(page.address.starts_with("ms-settings:"));
            assert_eq!(page.words, page.words.to_lowercase(), "{}", page.name);
            assert!(
                PAGES[..at]
                    .iter()
                    .all(|other| other.address != page.address)
            );
        }
    }
}
