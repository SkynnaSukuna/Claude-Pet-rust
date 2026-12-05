//! The icon beside the clock, and the menu it shares with a right-click on
//! the pet.

use std::mem::size_of;
use std::slice;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu,
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, PostMessageW, SetForegroundWindow,
    TrackPopupMenu, HICON, HMENU, ICONINFO, MENU_ITEM_FLAGS, MF_BYCOMMAND, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_NULL,
};

use super::window::dib;
use crate::brain::Brain;
use crate::music::Mode;
use crate::seasons::Season;
use crate::shell::{
    icon_mask, mask_stride, menu_text, paint_icon, winter_kind_label, Size, MAX_WINTER_DECORATIONS,
    WINTER_KINDS, WINTER_KIND_COUNT,
};
use crate::sprites::{self, Canvas, PropKind, View};

/// The message the tray icon sends to the pet's window; `lparam` holds the
/// mouse message that happened on the icon.
pub const TRAY_MESSAGE: u32 = WM_APP + 1;

const MAX_ICON: usize = 64;

pub struct Tray {
    hwnd: HWND,
    icon: Option<HICON>,
}

impl Tray {
    pub fn new(hwnd: HWND, hat: bool) -> Tray {
        let tray = Tray {
            hwnd,
            icon: make_icon(hat),
        };
        tray.add();
        tray
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: self.icon.unwrap_or_default(),
            ..Default::default()
        };
        for (slot, unit) in data.szTip.iter_mut().zip("clawdpet".encode_utf16()) {
            *slot = unit;
        }
        data
    }

    /// Put the icon beside the clock. Also called when the taskbar restarts,
    /// which forgets every icon.
    pub fn add(&self) {
        if self.icon.is_some() {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &self.data());
            }
        }
    }

    pub fn set_hat(&mut self, hat: bool) {
        let Some(icon) = make_icon(hat) else {
            return;
        };
        let old = self.icon.replace(icon);
        unsafe {
            match old {
                Some(old) => {
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data());
                    let _ = DestroyIcon(old);
                }
                None => self.add(),
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(icon) = self.icon {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
                let _ = DestroyIcon(icon);
            }
        }
    }
}

/// The pet's own picture as an icon of the size the taskbar uses.
fn make_icon(hat: bool) -> Option<HICON> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, MAX_ICON as i32);
    let side = size as usize;
    let mut canvas = Canvas::new();
    sprites::compose(
        &View {
            hat,
            ..View::default()
        },
        &mut canvas,
    );

    let (colour, bits) = dib(None, size, size)?;
    let mut mask = [0u8; MAX_ICON * MAX_ICON / 8];
    unsafe {
        let pixels = slice::from_raw_parts_mut(bits, side * side);
        paint_icon(&canvas, side, pixels);
        icon_mask(pixels, side, &mut mask[..mask_stride(side) * side]);

        let mask = CreateBitmap(size, size, 1, 1, Some(mask.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: colour,
        };
        // The icon keeps its own copy of both pictures.
        let icon = if mask.is_invalid() {
            None
        } else {
            CreateIconIndirect(&info).ok()
        };
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

const DANCE_TO: [(&str, Mode); 3] = [
    ("Music only (not films or YouTube)", Mode::Music),
    ("Anything with a steady beat", Mode::Any),
    ("Never", Mode::Off),
];

const ID_ALWAYS: u32 = 1;
const ID_HAT: u32 = 2;
const ID_PARTY: u32 = 3;
const ID_AUTOSTART: u32 = 4;
const ID_REPORT: u32 = 5;
const ID_QUIT: u32 = 6;
const ID_CHRISTMAS: u32 = 7;
const ID_UPDATE: u32 = 8;
const ID_MODE: u32 = 10;
const ID_SIZE: u32 = 20;
const ID_SEASON: u32 = 50;
const ID_GIFT_REWARD: u32 = 60;
const GIFT_REWARD_LABELS: [&str; 4] = [
    "Заводной пингвин",
    "Праздничный поезд",
    "Полярный фонарик",
    "Звёздные пузыри",
];
const SEASON_CHOICES: [(Season, &str); 5] = [
    (Season::Off, "Выключены"),
    (Season::Winter, "Зима — снег, снежки и подарки"),
    (Season::Autumn, "Осень — кучки листьев и прыжки"),
    (Season::Summer, "Лето — сочные краски и игры"),
    (Season::Spring, "Весна — лепестки, горка и качели"),
];
const ID_DO: u32 = 100;
const ID_WINTER: u32 = 1000;
const ID_TREE_PALETTE: u32 = 700;
const TREE_PALETTE_LABELS: [&str; 7] = [
    "Разноцветная",
    "Синяя",
    "Красная",
    "Золотая",
    "Розовая",
    "Ледяная",
    "Зелёно-золотая",
];
const WINTER_ACTIONS_PER_KIND: u32 = 5;
const ID_WINTER_END: u32 = ID_WINTER + WINTER_KIND_COUNT as u32 * WINTER_ACTIONS_PER_KIND;

/// What the user picked from the menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Always,
    Hat,
    Christmas,
    Season(Season),
    RemoveGiftRewards(Option<usize>),
    TreePalette(u8),
    WinterAdd(PropKind, u32),
    WinterRemove(PropKind, u32),
    Mode(Mode),
    Party,
    /// An index into `Brain::menu_actions()`.
    Do(usize),
    Size(Size),
    Autostart,
    Report,
    Update,
    Quit,
}

impl Command {
    fn from_id(id: u32) -> Option<Command> {
        let nth = |first: u32| (id - first) as usize;
        if (ID_WINTER..ID_WINTER_END).contains(&id) {
            let item = id - ID_WINTER;
            let kind = *WINTER_KINDS.get((item / WINTER_ACTIONS_PER_KIND) as usize)?;
            return Some(match item % WINTER_ACTIONS_PER_KIND {
                0 => Command::WinterAdd(kind, 1),
                1 => Command::WinterAdd(kind, 5),
                2 => Command::WinterAdd(kind, 10),
                3 => Command::WinterRemove(kind, 1),
                _ => Command::WinterRemove(kind, u32::MAX),
            });
        }
        if (ID_SEASON..ID_SEASON + SEASON_CHOICES.len() as u32).contains(&id) {
            return Some(Command::Season(SEASON_CHOICES[(id - ID_SEASON) as usize].0));
        }
        if (ID_GIFT_REWARD..=ID_GIFT_REWARD + 4).contains(&id) {
            return Some(Command::RemoveGiftRewards(if id == ID_GIFT_REWARD + 4 {
                None
            } else {
                Some((id - ID_GIFT_REWARD) as usize)
            }));
        }
        if (ID_TREE_PALETTE..ID_TREE_PALETTE + TREE_PALETTE_LABELS.len() as u32).contains(&id) {
            return Some(Command::TreePalette((id - ID_TREE_PALETTE) as u8));
        }
        if (ID_DO..ID_WINTER).contains(&id) {
            let index = nth(ID_DO);
            return Brain::menu_actions().get(index).map(|_| Command::Do(index));
        }
        Some(match id {
            ID_ALWAYS => Command::Always,
            ID_HAT => Command::Hat,
            ID_CHRISTMAS => Command::Christmas,
            ID_PARTY => Command::Party,
            ID_AUTOSTART => Command::Autostart,
            ID_REPORT => Command::Report,
            ID_UPDATE => Command::Update,
            ID_QUIT => Command::Quit,
            ID_MODE..ID_SIZE => Command::Mode(DANCE_TO.get(nth(ID_MODE))?.1),
            ID_SIZE..ID_DO => Command::Size(*Size::ALL.get(nth(ID_SIZE))?),
            _ => return None,
        })
    }
}

/// What the menu shows as ticked, and its first lines.
pub struct MenuState<'a> {
    /// What the music watcher thinks is playing, and why.
    pub status: &'a str,
    pub update_version: Option<&'a str>,
    /// The app playing now, for "Always dance to"; empty when nothing plays.
    pub app: &'a str,
    pub always: bool,
    pub hat: bool,
    pub christmas: bool,
    pub season: Season,
    pub gift_rewards: [u32; 4],
    pub winter_counts: [u32; WINTER_KIND_COUNT],
    pub tree_palette: u8,
    pub mode: Mode,
    pub party: bool,
    /// None when the size was set on the command line.
    pub size: Option<Size>,
    pub autostart: bool,
}

fn checked(on: bool) -> MENU_ITEM_FLAGS {
    if on {
        MF_CHECKED
    } else {
        MF_STRING
    }
}

unsafe fn add(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) -> bool {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe { AppendMenuW(menu, MF_STRING | flags, id, PCWSTR(text.as_ptr())).is_ok() }
}

unsafe fn separator(menu: HMENU) {
    unsafe {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

unsafe fn submenu(menu: HMENU, text: &str) -> Option<HMENU> {
    unsafe {
        let sub = CreatePopupMenu().ok()?;
        if add(menu, MF_POPUP, sub.0 as usize, text) {
            Some(sub)
        } else {
            let _ = DestroyMenu(sub);
            None
        }
    }
}

/// Build the menu afresh; `track` shows it and throws it away.
pub fn build(state: &MenuState) -> Option<HMENU> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        if !state.status.is_empty() {
            add(menu, MF_GRAYED, 0, &menu_text(state.status, 90));
        }
        if let Some(version) = state.update_version {
            add(
                menu,
                MF_STRING,
                ID_UPDATE as usize,
                &format!("Update {version} — открыть GitHub"),
            );
        }
        // For a player the pet doesn't know: the user can say it plays music.
        if !state.app.is_empty() && state.mode == Mode::Music {
            let text = format!("Always dance to {}", menu_text(state.app, 40));
            add(menu, checked(state.always), ID_ALWAYS as usize, &text);
        }
        separator(menu);
        add(
            menu,
            checked(state.christmas),
            ID_CHRISTMAS as usize,
            "Christmas mod",
        );
        // The mod supplies its own hat; keep the independent preference for when it is off.
        let hat_flags = checked(state.hat || state.christmas)
            | if state.christmas {
                MF_GRAYED
            } else {
                MF_STRING
            };
        add(menu, hat_flags, ID_HAT as usize, "New Year hat");
        if let Some(sub) = submenu(menu, "Сезонные моды") {
            for (index, (_, label)) in SEASON_CHOICES.iter().enumerate() {
                let id = ID_SEASON + index as u32;
                add(sub, MF_STRING, id as usize, label);
            }
            let last = ID_SEASON + SEASON_CHOICES.len() as u32 - 1;
            let current = ID_SEASON
                + SEASON_CHOICES
                    .iter()
                    .position(|(season, _)| *season == state.season)
                    .unwrap_or(0) as u32;
            let _ = CheckMenuRadioItem(sub, ID_SEASON, last, current, MF_BYCOMMAND.0);
        }
        if let Some(sub) = submenu(menu, "Находки из подарков") {
            add(sub, MF_GRAYED, 0, "Получаются только при открытии подарков");
            for (index, label) in GIFT_REWARD_LABELS.iter().enumerate() {
                let count = state.gift_rewards[index];
                add(
                    sub,
                    if count == 0 { MF_GRAYED } else { MF_STRING },
                    (ID_GIFT_REWARD + index as u32) as usize,
                    &format!("Убрать: {label} ({count})"),
                );
            }
            add(
                sub,
                if state.gift_rewards == [0; 4] {
                    MF_GRAYED
                } else {
                    MF_STRING
                },
                (ID_GIFT_REWARD + 4) as usize,
                "Убрать все находки",
            );
        }
        if let Some(sub) = submenu(menu, "Палитра ёлки") {
            for (index, label) in TREE_PALETTE_LABELS.iter().enumerate() {
                let id = ID_TREE_PALETTE + index as u32;
                add(
                    sub,
                    checked(state.tree_palette as usize == index),
                    id as usize,
                    label,
                );
            }
            let last = ID_TREE_PALETTE + TREE_PALETTE_LABELS.len() as u32 - 1;
            let current =
                ID_TREE_PALETTE + (state.tree_palette as usize % TREE_PALETTE_LABELS.len()) as u32;
            let _ = CheckMenuRadioItem(sub, ID_TREE_PALETTE, last, current, MF_BYCOMMAND.0);
        }
        if let Some(sub) = submenu(menu, "Зимние украшения") {
            let total: u64 = state
                .winter_counts
                .iter()
                .map(|&count| u64::from(count))
                .sum();
            for (index, &kind) in WINTER_KINDS.iter().enumerate() {
                let count = state.winter_counts[index];
                let label = format!("{} ({count})", winter_kind_label(kind));
                let Some(actions) = submenu(sub, &label) else {
                    continue;
                };
                let add_flags = if total >= u64::from(MAX_WINTER_DECORATIONS) {
                    MF_GRAYED
                } else {
                    MF_STRING
                };
                let remove_flags = if count == 0 { MF_GRAYED } else { MF_STRING };
                let action_labels = [
                    ("Добавить 1", add_flags),
                    ("Добавить 5", add_flags),
                    ("Добавить 10", add_flags),
                    ("Убрать 1", remove_flags),
                    ("Убрать все", remove_flags),
                ];
                for (action, (text, flags)) in action_labels.into_iter().enumerate() {
                    let id = ID_WINTER + index as u32 * WINTER_ACTIONS_PER_KIND + action as u32;
                    add(actions, flags, id as usize, text);
                }
            }
        }
        if let Some(sub) = submenu(menu, "Dance to") {
            let mut current = ID_MODE;
            for (id, (label, mode)) in (ID_MODE..).zip(DANCE_TO) {
                add(sub, MF_STRING, id as usize, label);
                if mode == state.mode {
                    current = id;
                }
            }
            let last = ID_MODE + DANCE_TO.len() as u32 - 1;
            let _ = CheckMenuRadioItem(sub, ID_MODE, last, current, MF_BYCOMMAND.0);
        }
        add(menu, checked(state.party), ID_PARTY as usize, "Party mode");
        if let Some(sub) = submenu(menu, "Do") {
            let mut actions = (ID_DO..).zip(Brain::menu_actions());
            for &(title, count) in Brain::menu_groups() {
                let group = submenu(sub, title).unwrap_or(sub);
                for (id, (label, _)) in actions.by_ref().take(count) {
                    add(group, MF_STRING, id as usize, label);
                }
            }
            for (id, (label, _)) in actions {
                add(sub, MF_STRING, id as usize, label);
            }
        }
        if let Some(sub) = submenu(menu, "Size") {
            for (id, size) in (ID_SIZE..).zip(Size::ALL) {
                add(sub, MF_STRING, id as usize, size.label());
                if state.size == Some(size) {
                    let last = ID_SIZE + Size::ALL.len() as u32 - 1;
                    let _ = CheckMenuRadioItem(sub, ID_SIZE, last, id, MF_BYCOMMAND.0);
                }
            }
        }
        add(
            menu,
            checked(state.autostart),
            ID_AUTOSTART as usize,
            "Start with Windows",
        );
        add(menu, MF_STRING, ID_REPORT as usize, "Save music report");
        separator(menu);
        add(menu, MF_STRING, ID_QUIT as usize, "Quit");
        Some(menu)
    }
}

/// Show the menu at the mouse, wait for the user and destroy the menu.
/// Windows keeps the pet's messages flowing while this waits, so the caller
/// must not hold on to the pet's state.
pub fn track(hwnd: HWND, menu: HMENU) -> Option<Command> {
    unsafe {
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let before = GetForegroundWindow();
        // A menu whose window is not in front never closes on a click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        // Hand the keyboard back to the window the user was working in.
        if GetForegroundWindow() == hwnd && !before.is_invalid() && before != hwnd {
            let _ = SetForegroundWindow(before);
        }
        Command::from_id(chosen.0 as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::winter_kind_index;
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuState, GetMenuStringW};

    #[test]
    fn gift_find_commands_only_remove_and_do_not_overlap_season_choices() {
        for kind in 0..4 {
            assert_eq!(
                Command::from_id(ID_GIFT_REWARD + kind as u32),
                Some(Command::RemoveGiftRewards(Some(kind)))
            );
        }
        assert_eq!(
            Command::from_id(ID_GIFT_REWARD + 4),
            Some(Command::RemoveGiftRewards(None))
        );
        assert_eq!(
            Command::from_id(ID_SEASON),
            Some(Command::Season(Season::Off))
        );
    }

    #[test]
    fn christmas_has_its_own_menu_command() {
        assert_eq!(Command::from_id(ID_CHRISTMAS), Some(Command::Christmas));
        assert_eq!(Command::from_id(ID_HAT), Some(Command::Hat));
        assert_eq!(Command::from_id(ID_PARTY), Some(Command::Party));
        assert_eq!(Command::from_id(0), None);
    }

    #[test]
    fn season_menu_ids_cover_every_particle_mode() {
        for (index, (season, _)) in SEASON_CHOICES.iter().enumerate() {
            assert_eq!(
                Command::from_id(ID_SEASON + index as u32),
                Some(Command::Season(*season))
            );
        }
        assert_eq!(
            Command::from_id(ID_SEASON + SEASON_CHOICES.len() as u32),
            None
        );
        assert_eq!(Command::from_id(ID_CHRISTMAS), Some(Command::Christmas));
        assert_eq!(Command::from_id(ID_HAT), Some(Command::Hat));
    }

    #[test]
    fn winter_decoration_commands_cover_every_kind_and_operation() {
        for (index, &kind) in WINTER_KINDS.iter().enumerate() {
            let base = ID_WINTER + index as u32 * WINTER_ACTIONS_PER_KIND;
            assert_eq!(winter_kind_index(kind), Some(index));
            assert_eq!(Command::from_id(base), Some(Command::WinterAdd(kind, 1)));
            assert_eq!(
                Command::from_id(base + 1),
                Some(Command::WinterAdd(kind, 5))
            );
            assert_eq!(
                Command::from_id(base + 2),
                Some(Command::WinterAdd(kind, 10))
            );
            assert_eq!(
                Command::from_id(base + 3),
                Some(Command::WinterRemove(kind, 1))
            );
            assert_eq!(
                Command::from_id(base + 4),
                Some(Command::WinterRemove(kind, u32::MAX))
            );
        }
        assert_eq!(Command::from_id(ID_WINTER_END), None);
    }

    #[test]
    fn tree_palette_menu_ids_cover_every_palette_and_do_not_overlap_other_actions() {
        for palette in 0..sprites::TREE_PALETTE_COUNT {
            assert_eq!(
                Command::from_id(ID_TREE_PALETTE + palette as u32),
                Some(Command::TreePalette(palette))
            );
        }
        assert_eq!(
            Command::from_id(ID_TREE_PALETTE + TREE_PALETTE_LABELS.len() as u32),
            None
        );
    }

    #[test]
    fn christmas_menu_reflects_the_mode_and_restores_the_hat_toggle() {
        for christmas in [false, true] {
            for hat in [false, true] {
                let menu = build(&MenuState {
                    status: "",
                    update_version: Some("0.2.4"),
                    app: "",
                    always: false,
                    hat,
                    christmas,
                    season: Season::Off,
                    gift_rewards: [0; 4],
                    winter_counts: [1, 3, 2, 1, 2, 1, 1, 1, 1, 1],
                    tree_palette: 0,
                    mode: Mode::Music,
                    party: false,
                    size: Some(Size::Medium),
                    autostart: false,
                })
                .expect("create the pet's context menu");
                unsafe {
                    let mut text = [0u16; 128];
                    let len = GetMenuStringW(menu, ID_UPDATE, Some(&mut text), MF_BYCOMMAND);
                    assert!(String::from_utf16_lossy(&text[..len as usize]).contains("0.2.4"));
                }
                assert_eq!(Command::from_id(ID_UPDATE), Some(Command::Update));
                let (mode_flags, hat_flags, label) = unsafe {
                    let mut text = [0u16; 64];
                    let len = GetMenuStringW(menu, ID_CHRISTMAS, Some(&mut text), MF_BYCOMMAND);
                    let result = (
                        GetMenuState(menu, ID_CHRISTMAS, MF_BYCOMMAND),
                        GetMenuState(menu, ID_HAT, MF_BYCOMMAND),
                        String::from_utf16_lossy(&text[..len as usize]),
                    );
                    DestroyMenu(menu).expect("dispose the context menu");
                    result
                };
                assert_ne!(mode_flags, u32::MAX, "Christmas item exists");
                assert_eq!(label, "Christmas mod");
                assert_eq!(mode_flags & MF_CHECKED.0 != 0, christmas);
                assert_eq!(
                    mode_flags & MF_GRAYED.0,
                    0,
                    "the mod can always be turned off"
                );
                assert_eq!(hat_flags & MF_CHECKED.0 != 0, hat || christmas);
                assert_eq!(hat_flags & MF_GRAYED.0 != 0, christmas);
            }
        }
    }
}
