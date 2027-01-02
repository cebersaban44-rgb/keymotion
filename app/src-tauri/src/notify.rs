//! Windows notifications, and opening the project's own pages in the
//! browser (the support list, a new issue with its form).
//!
//! Windows shows a notification under its app id, with that id's name and
//! logo. The app registers its bundle identifier at start
//! (`kb_winsys::appid`: the name "Keymotion" and the logo as a PNG in the
//! local data folder), so notifications say Keymotion, with or without a
//! Start menu shortcut. Should that fail, the app borrows PowerShell's id,
//! which every Windows knows, so the notification still shows (under
//! PowerShell's name); a development build does so until it has registered.
//!
//! Windows drops what it gets under an id it does not know, and says
//! nothing. So that is an error here ([`show`]), and what Windows says
//! later (`Failed`) goes to the log.

use crate::dto::IssueKind;
use crate::updates::{ADDRESS_OPEN, SCHEME};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// PowerShell's app id: registered on every Windows; the fallback above.
const DEV_APP_ID: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

/// The logo notifications show (written next to the app's local data).
const ICON: &[u8] = include_bytes!("../icons/128x128.png");
const ICON_FILE: &str = "notification-icon.png";

/// The app's own id is registered with its name and logo.
static REGISTERED: AtomicBool = AtomicBool::new(false);
/// Registering it was tried, and Windows does not know it all the same.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Register `identifier` as "Keymotion" with its logo (written into
/// `dir`). Call once at start, before anything is shown. The Store build
/// needs none: its package gives notifications its name and logo.
pub fn register(identifier: &str, dir: &Path) {
    // The keyboard simulator writes nothing outside its own folders (its
    // notifications keep the development name).
    if crate::channel::store() || crate::simulated() {
        return;
    }
    let icon = dir.join(ICON_FILE);
    // The name is what counts: without the logo Windows shows a plain one.
    if let Err(e) = write_logo(dir, &icon) {
        tracing::warn!("notification logo not written: {e}");
    }
    let name = if cfg!(feature = "beside") { "Keymotion (deneme)" } else { "Keymotion" };
    if let Err(e) = kb_winsys::appid::register(identifier, name, &icon) {
        tracing::warn!("notifications not fully registered: {e}");
    }
    // By now, or from an earlier start.
    let known = kb_winsys::appid::registered(identifier);
    REGISTERED.store(known, Ordering::SeqCst);
    REFUSED.store(!known, Ordering::SeqCst);
    if !known {
        tracing::warn!("Windows does not know Keymotion's app id: notifications have a borrowed name");
    }
}

fn write_logo(dir: &Path, icon: &Path) -> std::io::Result<()> {
    if std::fs::read(icon).ok().as_deref() == Some(ICON) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(icon, ICON)
}

/// Pages the app may open: only the project's own GitHub pages and its
/// documentation site.
const PROJECT_PAGES: &str = "https://github.com/cebersaban44-rgb/keymotion/";
const DOCS_SITE: &str = "https://cebersaban44-rgb.github.io/keymotion/";
/// The project's GitHub page itself (an inbox button may lead there).
const PROJECT_ROOT: &str = "https://github.com/cebersaban44-rgb/keymotion";

/// The app id notifications are shown under.
pub fn app_id(identifier: &str) -> String {
    let (registered, refused) = (REGISTERED.load(Ordering::SeqCst), REFUSED.load(Ordering::SeqCst));
    let id = if borrows(tauri::is_dev(), registered, refused) { DEV_APP_ID } else { identifier };
    id.to_string()
}

/// The app's own id is not to be used. Not asked yet says nothing in a
/// release: a program without a window (`look.rs`) never registers, the app
/// did before it.
fn borrows(dev: bool, registered: bool, refused: bool) -> bool {
    !registered && (dev || refused)
}

/// Windows shows what it gets under `app_id`. The simulator's id is known
/// nowhere on purpose: its notifications are for the log alone.
fn known(app_id: &str) -> bool {
    app_id == DEV_APP_ID || crate::channel::store() || crate::simulated() || kb_winsys::appid::registered(app_id)
}

/// Text for the notification XML. Characters XML has no place for are left
/// out: with one of them Windows would refuse the notification every time.
fn escape(s: &str) -> String {
    let allowed = |c: &char| matches!(c, '\t' | '\n') || !(c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}'));
    let s: String = s.chars().filter(allowed).collect();
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// A notification: a title, an optional line under it, and what clicking
/// it or its buttons does.
#[derive(Debug, Clone, Default)]
pub struct Notice<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// The address opened when the notification itself is clicked: a page
    /// of the project's, or the app's own `keymotion:` address (`links`).
    /// Without one, Windows does its default (it starts the app).
    pub open: Option<&'a str>,
    /// Buttons: the label, and the address the button opens (`None`: the
    /// button only closes the notification).
    pub buttons: Vec<(&'a str, Option<&'a str>)>,
    /// A later notification with the same tag replaces this one, and
    /// [`remove`] takes it back. At most 64 characters.
    pub tag: Option<&'a str>,
    /// Straight to the notification centre, without appearing on screen.
    pub quiet: bool,
}

/// The notification's XML, with no sound of its own (the reminder plays
/// the Windows sound when asked to). Clicks open addresses ("protocol"
/// activation): they work after the notification has gone to the
/// notification centre too, where the click event of a program without a
/// package does not (kb_winsys::protocol).
///
/// `family`: the package this copy runs from (the Store's). Its own
/// `keymotion:` addresses name it, so they open this copy even where the
/// GitHub copy beside it has registered the same scheme
/// (`ProtocolActivationTargetApplicationPfn` in Microsoft's toast schema).
fn notice_xml(n: &Notice, family: Option<&str>) -> String {
    let body = if n.body.is_empty() { String::new() } else { format!("<text>{}</text>", escape(n.body)) };
    let target = |address: &str| {
        family
            .filter(|_| crate::updates::link(&[address]).is_some())
            .map(|f| format!(" protocolActivationTargetApplicationPfn=\"{}\"", escape(f)))
            .unwrap_or_default()
    };
    let open = n
        .open
        .map(|a| format!(" launch=\"{}\" activationType=\"protocol\"{}", escape(a), target(a)))
        .unwrap_or_default();
    let buttons: String = n
        .buttons
        .iter()
        .map(|(label, address)| match address {
            Some(a) => {
                format!(
                    "<action content=\"{}\" activationType=\"protocol\" arguments=\"{}\"{}/>",
                    escape(label),
                    escape(a),
                    target(a)
                )
            }
            None => format!("<action content=\"{}\" activationType=\"system\" arguments=\"dismiss\"/>", escape(label)),
        })
        .collect();
    let actions = if buttons.is_empty() { String::new() } else { format!("<actions>{buttons}</actions>") };
    format!(
        "<toast{open}><visual><binding template=\"ToastGeneric\"><text>{}</text>{body}</binding></visual>{actions}<audio silent=\"true\"/></toast>",
        escape(n.title)
    )
}

/// Show a notification now: a title and an optional line.
pub fn show(app_id: &str, title: &str, body: &str) -> Result<(), String> {
    show_notice(app_id, &Notice { title, body, ..Notice::default() })
}

/// Show a notification with buttons now.
pub fn show_notice(app_id: &str, n: &Notice) -> Result<(), String> {
    if !known(app_id) {
        return Err(format!("Windows does not know the app id {app_id} and would show nothing"));
    }
    let borrowed = app_id == DEV_APP_ID && !crate::simulated();
    let ours = || std::env::current_exe().is_ok_and(|exe| kb_winsys::protocol::opens(SCHEME, &exe));
    let open = opened_by(n.open, borrowed, ours)?;
    let n = &Notice { open, ..n.clone() };
    sys::show(app_id, &notice_xml(n, crate::channel::family()), n.tag, n.quiet)
}

/// What a click on a notification opens: `open`, and where the id is
/// PowerShell's always something, as Windows would start PowerShell for it.
/// Without the app's address (`ours`: it reaches this program) better no
/// notification than one that opens another program.
fn opened_by(open: Option<&str>, borrowed: bool, ours: impl FnOnce() -> bool) -> Result<Option<&str>, String> {
    if !borrowed {
        return Ok(open);
    }
    if !ours() {
        return Err("neither Keymotion's app id nor its address is registered: a click would open PowerShell".into());
    }
    Ok(open.or(Some(ADDRESS_OPEN)))
}

/// Take a notification back from the notification centre by its tag (one
/// that isn't there any more: nothing to do).
pub fn remove(app_id: &str, tag: &str) -> Result<(), String> {
    sys::remove(app_id, tag)
}

/// Windows doesn't show Keymotion's notifications: turned off for it or
/// for every app.
pub fn blocked(app_id: &str) -> bool {
    sys::blocked(app_id)
}

#[cfg(windows)]
mod sys {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        NotificationSetting, ToastFailedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier,
    };

    /// The Store build shows under its package's own app id.
    fn notifier(app_id: &str) -> windows::core::Result<ToastNotifier> {
        if crate::channel::store() {
            ToastNotificationManager::CreateToastNotifier()
        } else {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))
        }
    }

    pub fn show(app_id: &str, xml: &str, tag: Option<&str>, quiet: bool) -> Result<(), String> {
        let show = || -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            if let Some(tag) = tag {
                toast.SetTag(&HSTRING::from(tag))?;
            }
            if quiet {
                toast.SetSuppressPopup(true)?;
            }
            // Said later, if at all: Windows could not show it after all.
            toast.Failed(&TypedEventHandler::<ToastNotification, ToastFailedEventArgs>::new(|_, args| {
                let code = args.as_ref().and_then(|a| a.ErrorCode().ok()).map_or(0, |c| c.0);
                tracing::warn!("Windows did not show a notification (0x{code:08X})");
                Ok(())
            }))?;
            notifier(app_id)?.Show(&toast)
        };
        show().map_err(|e| e.to_string())
    }

    pub fn remove(app_id: &str, tag: &str) -> Result<(), String> {
        let (tag, group) = (HSTRING::from(tag), HSTRING::new());
        ToastNotificationManager::History()
            .and_then(|h| {
                if crate::channel::store() {
                    h.RemoveGroupedTag(&tag, &group)
                } else {
                    h.RemoveGroupedTagWithId(&tag, &group, &HSTRING::from(app_id))
                }
            })
            .map_err(|e| e.to_string())
    }

    /// `false` when Windows doesn't say (an app it hasn't seen yet).
    pub fn blocked(app_id: &str) -> bool {
        notifier(app_id).and_then(|n| n.Setting()).is_ok_and(|s| s != NotificationSetting::Enabled)
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn show(_app_id: &str, _xml: &str, _tag: Option<&str>, _quiet: bool) -> Result<(), String> {
        Err("notifications are only available on Windows".into())
    }

    pub fn remove(_app_id: &str, _tag: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn blocked(_app_id: &str) -> bool {
        false
    }
}

/// Whether `url` is one of the project's own pages, written plainly.
pub(crate) fn project_page(url: &str) -> bool {
    let root = url.strip_prefix(PROJECT_ROOT).is_some_and(|rest| rest.is_empty() || rest.starts_with('#'));
    (root || url.starts_with(PROJECT_PAGES) || url.starts_with(DOCS_SITE))
        && url.len() < 300
        && !url.contains("..")
        && url.chars().all(|c| c.is_ascii_alphanumeric() || "-._~/:#".contains(c))
}

/// Open one of the project's own pages in the default browser.
pub fn open_project_page(url: &str) -> Result<(), String> {
    if !project_page(url) {
        return Err("not a project page".into());
    }
    open(url)
}

/// Whether `url` is one of AJAZZ's own pages for its keyboards, to the
/// letter.
pub(crate) fn makers_page(url: &str) -> bool {
    kb_devices::Protocol::ALL.iter().any(|p| p.facts().makers_page == Some(url))
}

/// Open AJAZZ's own page for a keyboard (`UnsupportedKeyboard::makers_page`)
/// in the default browser.
pub fn open_makers_page(url: &str) -> Result<(), String> {
    if !makers_page(url) {
        return Err("not a page of the keyboard's maker".into());
    }
    open(url)
}

/// Longest issue title passed on (GitHub keeps 256 characters).
const TITLE_MAX: usize = 120;
/// Longest keyboard name passed on.
const MODEL_MAX: usize = 80;

/// The address of a new issue on the project's GitHub page, with the form
/// for `kind` (`.github/ISSUE_TEMPLATE`), its title and, for a keyboard,
/// the model field filled in. Everything the caller gives is encoded, so
/// the address stays the project's.
pub fn issue_form_url(kind: IssueKind, title: &str, model: Option<&str>) -> String {
    let template = match kind {
        IssueKind::Bug => "bug.yml",
        IssueKind::Keyboard => "keyboard.yml",
        IssueKind::Idea => "idea.yml",
    };
    let mut url = format!("{PROJECT_PAGES}issues/new?template={template}");
    // It ends up on a public page, and may hold an error's own words.
    let title: String = crate::logging::redact(title.trim()).chars().take(TITLE_MAX).collect();
    if !title.is_empty() {
        url.push_str("&title=");
        url.push_str(&encode(&title));
    }
    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        url.push_str("&model=");
        url.push_str(&encode(&model.chars().take(MODEL_MAX).collect::<String>()));
    }
    url
}

/// Open a new issue with its form in the default browser.
pub fn open_issue_form(kind: IssueKind, title: &str, model: Option<&str>) -> Result<(), String> {
    open(&issue_form_url(kind, title, model))
}

/// Percent-encoding for a query value: only unreserved characters stay.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Open the page in the default browser (`explorer.exe` opened the
/// Documents folder for an address with a query; K4).
fn open(url: &str) -> Result<(), String> {
    kb_winsys::shell::open_url(url).inspect_err(|e| tracing::warn!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast_xml(title: &str, body: &str) -> String {
        notice_xml(&Notice { title, body, ..Notice::default() }, None)
    }

    /// A build whose id Windows refused borrows one it knows; before, only a
    /// development build did, and the others showed nothing.
    #[test]
    fn an_id_windows_refused_is_not_used() {
        assert!(borrows(false, false, true), "a release");
        assert!(borrows(true, false, false), "a development build that has not registered");
        assert!(!borrows(false, false, false), "the look at sign-in: the app has registered");
        assert!(!borrows(true, true, false) && !borrows(false, true, false));
    }

    /// Under PowerShell's id a click starts PowerShell, unless it is told
    /// what to open.
    #[test]
    fn a_click_never_opens_another_program() {
        let page = Some("keymotion://inbox");
        assert_eq!(opened_by(None, false, || unreachable!()), Ok(None), "under its own id as before");
        assert_eq!(opened_by(None, true, || true), Ok(Some(ADDRESS_OPEN)));
        assert_eq!(opened_by(page, true, || true), Ok(page));
        assert!(opened_by(page, true, || false).is_err() && opened_by(None, true, || false).is_err());
    }

    /// A logo that can't be written (a full disk, a folder in the way) costs
    /// the logo, not the name.
    #[cfg(windows)]
    #[test]
    fn without_its_logo_the_name_is_registered_all_the_same() {
        let id = format!("dev.keymotion.test-logo-{}", std::process::id());
        let in_the_way = std::env::temp_dir().join(&id);
        std::fs::write(&in_the_way, "a file, no folder").unwrap();
        register(&id, &in_the_way.join("data"));
        let (known, used) = (kb_winsys::appid::registered(&id), app_id(&id));
        kb_winsys::appid::unregister(&id);
        let _ = std::fs::remove_file(&in_the_way);
        assert!(known);
        assert_eq!(used, id);
        assert!(!kb_winsys::appid::registered(&id), "nothing is left behind");
    }

    /// Windows drops a notification of an id it does not know, without a
    /// word: on the owner's computer not one of a build appeared whose id
    /// was not registered, and the log said they had been shown.
    #[cfg(windows)]
    #[test]
    fn an_id_windows_does_not_know_is_an_error() {
        let id = format!("dev.keymotion.test-{}", std::process::id());
        assert!(show(&id, "A test of Keymotion", "").is_err());
    }

    #[test]
    fn notification_text_is_escaped() {
        let xml = toast_xml("Su <iç> & \"dinlen\"", "");
        assert!(xml.contains("<text>Su &lt;iç&gt; &amp; &quot;dinlen&quot;</text></binding>"));
        assert!(toast_xml("Ara", "Annemi").contains("<text>Ara</text><text>Annemi</text>"));
        // What XML can't hold would make Windows refuse it.
        assert!(
            toast_xml("A\u{0}b\u{1b}[31m\u{7}c\u{FFFF}\r", "d\ne").contains("<text>Ab[31mc</text><text>d\ne</text>")
        );
        // A plain notification has no click of its own and no buttons.
        assert!(toast_xml("Ara", "").starts_with("<toast><visual>"));
        assert!(!toast_xml("Ara", "").contains("<actions>"));
    }

    #[test]
    fn clicks_and_buttons_open_addresses() {
        let notice = Notice {
            title: "Keymotion 1.1.0 hazır",
            body: "",
            open: Some("keymotion://update"),
            buttons: vec![("Şimdi güncelle", Some("keymotion://update/install?t=ab&c")), ("Sonra", None)],
            tag: Some("update"),
            quiet: false,
        };
        let xml = notice_xml(&notice, None);
        assert!(xml.starts_with("<toast launch=\"keymotion://update\" activationType=\"protocol\"><visual>"), "{xml}");
        assert!(xml.contains(
            "<actions><action content=\"Şimdi güncelle\" activationType=\"protocol\" arguments=\"keymotion://update/install?t=ab&amp;c\"/>\
             <action content=\"Sonra\" activationType=\"system\" arguments=\"dismiss\"/></actions><audio silent=\"true\"/></toast>"
        ), "{xml}");
    }

    #[test]
    fn the_store_copys_own_addresses_open_the_store_copy() {
        let notice = Notice {
            title: "Keymotion 1.4.3 kuruldu",
            open: Some("keymotion://open"),
            buttons: vec![("Neler yeni", Some("https://cebersaban44-rgb.github.io/keymotion/")), ("Sonra", None)],
            ..Notice::default()
        };
        let xml = notice_xml(&notice, Some("Keymotion_x"));
        assert!(
            xml.starts_with(
                "<toast launch=\"keymotion://open\" activationType=\"protocol\" \
                 protocolActivationTargetApplicationPfn=\"Keymotion_x\"><visual>"
            ),
            "{xml}"
        );
        assert_eq!(xml.matches("protocolActivationTargetApplicationPfn").count(), 1, "the browser's page is not ours");
        assert!(!notice_xml(&notice, None).contains("protocolActivationTargetApplicationPfn"));
    }

    #[test]
    fn issue_addresses_are_the_projects_and_encoded() {
        assert_eq!(
            issue_form_url(IssueKind::Idea, "", None),
            "https://github.com/cebersaban44-rgb/keymotion/issues/new?template=idea.yml"
        );
        let url = issue_form_url(IssueKind::Bug, "[Problem] Couldn't save & \"x\" ğ", None);
        assert_eq!(
            url,
            "https://github.com/cebersaban44-rgb/keymotion/issues/new?template=bug.yml\
             &title=%5BProblem%5D%20Couldn%27t%20save%20%26%20%22x%22%20%C4%9F"
        );
        let url = issue_form_url(IssueKind::Keyboard, "[Keyboard] SONiX AK820 PRO", Some("SONiX AK820 PRO"));
        assert!(
            url.contains("template=keyboard.yml&title=%5BKeyboard%5D%20SONiX%20AK820%20PRO&model=SONiX%20AK820%20PRO")
        );
        // Long titles are cut; nothing can leave the project's address.
        let long = issue_form_url(IssueKind::Bug, &"a".repeat(500), Some("&template=x"));
        assert!(long.len() < 400 && long.ends_with("&model=%26template%3Dx"), "{long}");
    }

    #[test]
    fn ajazzs_pages_are_opened_to_the_letter() {
        let pages: Vec<&str> = kb_devices::Protocol::ALL.iter().filter_map(|p| p.facts().makers_page).collect();
        assert!(!pages.is_empty());
        for page in pages {
            assert!(makers_page(page) && page.starts_with("https://") && !project_page(page), "{page}");
            for other in [format!("{page}?x=1"), format!("{page}x"), page.replace("https", "http")] {
                assert!(!makers_page(&other), "{other}");
            }
        }
        assert!(!makers_page("") && !makers_page("https://github.com/cebersaban44-rgb/keymotion"));
    }

    #[test]
    fn only_project_pages_are_opened() {
        assert!(project_page("https://github.com/cebersaban44-rgb/keymotion/releases/tag/v0.1.0"));
        assert!(project_page("https://cebersaban44-rgb.github.io/keymotion/tr/help/keyboards/"));
        assert!(!project_page("https://cebersaban44-rgb.github.io/keymotion.example.com/"));
        assert!(!project_page("https://cebersaban44-rgb.github.io/other-site/"));
        assert!(!project_page("https://github.com/someone-else/repo"));
        assert!(project_page("https://github.com/cebersaban44-rgb/keymotion"));
        assert!(project_page("https://github.com/cebersaban44-rgb/keymotion#readme"));
        assert!(!project_page("https://github.com/cebersaban44-rgb/keymotion-evil"));
        assert!(!project_page("https://github.com/cebersaban44-rgb/keymotionx/"));
        assert!(!project_page("https://github.com/cebersaban44-rgb/keymotion/../../someone-else"));
        assert!(!project_page("https://github.com/cebersaban44-rgb/keymotion/\" & calc"));
        assert!(!project_page("file:///C:/Windows/System32/calc.exe"));
    }
}
