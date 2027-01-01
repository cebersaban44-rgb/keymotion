//! The inbox's own words on the backend side, in the four UI languages:
//! the reply items made here (their title and button), the tray menu's
//! line and the Windows notification. The UI's words for the tray come
//! from the UI (`TrayTexts`, i18n.rs); these few are the backend's because
//! it makes the items and the notification by itself, also before the UI
//! has loaded. A language not listed reads English.

/// A text the backend writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// A reply item's button: opens the report in "Your reports".
    OpenReport,
    /// A reply item's title.
    ReplyTitle,
    /// The title of a reply that asks something.
    AskTitle,
    /// Added under a reply that says which version fixed it. `{version}`.
    FixedIn,
    /// The tray menu's line (the count follows in brackets).
    Tray,
    /// The notification's title for a new message.
    NoticeNew,
    /// The notification's title for a new reply (as the UI's reply card).
    NoticeReply,
    /// The notification's title for a reply that asks something, or a
    /// question to this person.
    NoticeAsk,
    /// The notification's title for "your keyboard is supported now".
    NoticeSupport,
    /// The notification's title for several replies in one. `{n}`, 2 or more.
    NoticeReplies,
    /// The same for several messages of any kind.
    NoticeMessages,
    /// The button of an announcement's notification that ends them.
    NoticeNewsOff,
    /// A new version, told at sign-in without the page (look.rs), in the
    /// page's own words: the title (`{version}`), the line and the buttons.
    UpdateTitle,
    UpdateBody,
    UpdateInstall,
    UpdateLater,
}

/// `text` in `lang` ("en", "tr", "ru", "zh-CN"); English for any other.
pub fn text(lang: &str, text: Text) -> &'static str {
    use Text::*;
    match (lang, text) {
        ("tr", OpenReport) => "Raporu aç",
        ("tr", ReplyTitle) => "Raporunuza cevap",
        ("tr", AskTitle) => "Raporunuzla ilgili bir soru",
        ("tr", NoticeAsk) => "Keymotion size bir şey soruyor",
        ("tr", FixedIn) => "{version} sürümünde düzeltildi",
        ("tr", Tray) => "Gelen kutusu",
        ("tr", NoticeNew) => "Keymotion'dan yeni mesaj",
        ("tr", NoticeReply) => "Keymotion'dan cevap var",
        ("tr", NoticeSupport) => "Klavyenizle ilgili haber var",
        ("tr", NoticeReplies) => "Keymotion'dan {n} yeni cevap",
        ("tr", NoticeMessages) => "Keymotion'dan {n} yeni mesaj",
        ("tr", NoticeNewsOff) => "Bu bildirimleri kapat",
        ("tr", UpdateTitle) => "Keymotion'ın yeni sürümü çıktı: {version}",
        ("tr", UpdateBody) => "Kurunca uygulama kapanır ve birkaç saniyede yeniden açılır.",
        ("tr", UpdateInstall) => "Şimdi güncelle",
        ("tr", UpdateLater) => "Sonra",
        ("ru", OpenReport) => "Открыть обращение",
        ("ru", ReplyTitle) => "Ответ на ваше обращение",
        ("ru", AskTitle) => "Вопрос о вашем обращении",
        ("ru", NoticeAsk) => "Вопрос от Keymotion",
        ("ru", FixedIn) => "Исправлено в версии {version}",
        ("ru", Tray) => "Входящие",
        ("ru", NoticeNew) => "Новое сообщение от Keymotion",
        ("ru", NoticeReply) => "Ответ от Keymotion",
        ("ru", NoticeSupport) => "Новость о вашей клавиатуре",
        ("ru", NoticeReplies) => "Новых ответов от Keymotion: {n}",
        ("ru", NoticeMessages) => "Новых сообщений от Keymotion: {n}",
        ("ru", NoticeNewsOff) => "Отключить такие уведомления",
        ("ru", UpdateTitle) => "Вышла новая версия Keymotion: {version}",
        ("ru", UpdateBody) => "При установке приложение закроется и через несколько секунд откроется снова.",
        ("ru", UpdateInstall) => "Обновить сейчас",
        ("ru", UpdateLater) => "Позже",
        ("zh-CN", OpenReport) => "打开报告",
        ("zh-CN", ReplyTitle) => "对你的报告的回复",
        ("zh-CN", AskTitle) => "关于你的报告的问题",
        ("zh-CN", NoticeAsk) => "Keymotion 想问你一个问题",
        ("zh-CN", FixedIn) => "已在 {version} 版本中修复",
        ("zh-CN", Tray) => "收件箱",
        ("zh-CN", NoticeNew) => "Keymotion 发来新消息",
        ("zh-CN", NoticeReply) => "Keymotion 回复了你",
        ("zh-CN", NoticeSupport) => "关于你的键盘有新消息",
        ("zh-CN", NoticeReplies) => "Keymotion 有 {n} 条新回复",
        ("zh-CN", NoticeMessages) => "Keymotion 有 {n} 条新消息",
        ("zh-CN", NoticeNewsOff) => "关闭此类通知",
        ("zh-CN", UpdateTitle) => "Keymotion 有新版本：{version}",
        ("zh-CN", UpdateBody) => "安装时应用会关闭，几秒后重新打开。",
        ("zh-CN", UpdateInstall) => "立即更新",
        ("zh-CN", UpdateLater) => "稍后",
        (_, OpenReport) => "Open the report",
        (_, ReplyTitle) => "Reply to your report",
        (_, AskTitle) => "A question about your report",
        (_, NoticeAsk) => "Keymotion has a question for you",
        (_, FixedIn) => "Fixed in version {version}",
        (_, Tray) => "Inbox",
        (_, NoticeNew) => "New message from Keymotion",
        (_, NoticeReply) => "There's a reply from Keymotion",
        (_, NoticeSupport) => "News about your keyboard",
        (_, NoticeReplies) => "{n} new replies from Keymotion",
        (_, NoticeMessages) => "{n} new messages from Keymotion",
        (_, NoticeNewsOff) => "Turn off these notifications",
        (_, UpdateTitle) => "A new version of Keymotion is out: {version}",
        (_, UpdateBody) => "Installing it closes the app and opens it again in a few seconds.",
        (_, UpdateInstall) => "Update now",
        (_, UpdateLater) => "Later",
    }
}

/// The tray menu's line: "Inbox", or "Inbox (3)" with unread messages.
/// `label` is the UI's word when it sent one, else the table's.
pub fn tray_line(lang: &str, label: Option<&str>, unread: u32) -> String {
    let label = label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or_else(|| text(lang, Text::Tray));
    if unread == 0 {
        label.to_string()
    } else {
        format!("{label} ({unread})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_text_and_others_read_english() {
        let all = [
            Text::OpenReport,
            Text::ReplyTitle,
            Text::AskTitle,
            Text::FixedIn,
            Text::Tray,
            Text::NoticeNew,
            Text::NoticeReply,
            Text::NoticeAsk,
            Text::NoticeSupport,
            Text::NoticeReplies,
            Text::NoticeMessages,
            Text::NoticeNewsOff,
            Text::UpdateTitle,
            Text::UpdateBody,
            Text::UpdateInstall,
            Text::UpdateLater,
        ];
        for t in all {
            let en = text("en", t);
            for lang in ["tr", "ru", "zh-CN"] {
                assert_ne!(text(lang, t), en, "{lang} {t:?}");
            }
            assert_eq!(text("de", t), en);
            assert_eq!(text("zh-cn", t), en, "language tags are exact");
        }
        assert_eq!(text("tr", Text::OpenReport), "Raporu aç");
        for lang in ["en", "tr", "ru", "zh-CN"] {
            assert!(text(lang, Text::FixedIn).contains("{version}"), "{lang}");
            assert!(text(lang, Text::NoticeReplies).contains("{n}"), "{lang}");
            assert!(text(lang, Text::NoticeMessages).contains("{n}"), "{lang}");
        }
    }

    #[test]
    fn a_new_version_is_told_in_the_pages_words() {
        let page = [
            ("en", include_str!("../../../src/lib/i18n/en.ts")),
            ("tr", include_str!("../../../src/lib/i18n/tr.ts")),
            ("ru", include_str!("../../../src/lib/i18n/ru.ts")),
            ("zh-CN", include_str!("../../../src/lib/i18n/zh-CN.ts")),
        ];
        for (lang, words) in page {
            for (key, t) in [
                ("notice.update.ready.title", Text::UpdateTitle),
                ("notice.update.ready.body", Text::UpdateBody),
                ("notice.update.install", Text::UpdateInstall),
                ("update.later", Text::UpdateLater),
            ] {
                let line = format!("  \"{key}\": \"{}\",", text(lang, t));
                assert!(words.contains(&line), "{lang}: {line}");
            }
        }
    }

    #[test]
    fn the_tray_line_counts_unread_messages() {
        assert_eq!(tray_line("tr", None, 0), "Gelen kutusu");
        assert_eq!(tray_line("tr", None, 3), "Gelen kutusu (3)");
        assert_eq!(tray_line("en", Some("Messages"), 2), "Messages (2)");
        assert_eq!(tray_line("ru", Some("  "), 1), "Входящие (1)", "an empty word from the UI is not used");
    }
}
