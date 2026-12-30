//! The keyboard shortcuts, and the ones the user changed. The window's key handler only knows the
//! default keys: what is pressed is turned into them first ([`traduci`]).

use crate::ui::{Combinazione, MainWindow, Scorciatoie, TastoDati};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The shortcuts that can be changed, by their default keys, in the order Settings shows them; ""
/// starts a new group.
const VOCI: &[&str] = &[
    "ctrl+o",
    "g",
    "ctrl+e",
    "ctrl+p",
    "f5",
    "f11",
    "ctrl+,",
    "",
    "ctrl+z",
    "ctrl+shift+z",
    "ctrl+c",
    "ctrl+v",
    "r",
    "q",
    "m",
    "z",
    "f",
    "\\",
    "n",
    "j",
    "s",
    "d",
    "t",
    "",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "p",
    "x",
    "u",
    "6",
    "7",
    "8",
    "9",
    "",
    "ctrl+a",
    "c",
    "ctrl+g",
    "ctrl+shift+g",
    "ctrl+'",
    "f2",
    "del",
    "",
    "[",
    "]",
    "h",
    "o",
];

/// Keys that keep their meaning: they answer dialogs, move around, or have a twin of their own.
const FISSE: &[&str] = &[
    "ctrl++", "ctrl+-", "ctrl+=", "ctrl+0", "ctrl+y", "+", "-", " ",
];

thread_local! {
    /// Default keys → the keys that do it now.
    static MIE: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// The changed ones, to be saved.
pub fn mie() -> BTreeMap<String, String> {
    MIE.with_borrow(Clone::clone)
}

/// Which keys do now what `id` did.
fn attuale(mie: &BTreeMap<String, String>, id: &str) -> String {
    mie.get(id).cloned().unwrap_or_else(|| id.to_string())
}

/// The function keys, as the window sends them.
const F: std::ops::RangeInclusive<char> = '\u{f704}'..='\u{f71b}';

/// What was pressed, by name: "ctrl+shift+z", "f5", "del"; `None` for a key that cannot be a
/// shortcut (Control on its own, Escape, the arrows).
fn nome(testo: &str, ctrl: bool, shift: bool) -> Option<String> {
    let mut c = testo.chars();
    let (Some(k), None) = (c.next(), c.next()) else {
        return None;
    };
    let base = match k {
        '\u{7f}' => "del".to_string(),
        k if F.contains(&k) => format!("f{}", k as u32 - 0xf703),
        k if k.is_control() || ('\u{e000}'..='\u{f8ff}').contains(&k) => return None,
        k => k.to_lowercase().collect(),
    };
    // On a symbol Shift already counts in what is written.
    let maiuscola = shift && ctrl && (k.is_alphabetic() || F.contains(&k));
    Some(format!(
        "{}{}{base}",
        if ctrl { "ctrl+" } else { "" },
        if maiuscola { "shift+" } else { "" }
    ))
}

/// The keys the handler knows for the ones pressed; empty when they were given up for others.
fn traduci(mie: &BTreeMap<String, String>, testo: &str, ctrl: bool, shift: bool) -> Combinazione {
    let uguale = Combinazione {
        testo: testo.into(),
        ctrl,
        shift,
    };
    if mie.is_empty() {
        return uguale;
    }
    let Some(premuta) = nome(testo, ctrl, shift) else {
        return uguale;
    };
    if let Some((id, _)) = mie.iter().find(|(_, v)| **v == premuta) {
        let resto = id.strip_prefix("ctrl+");
        let base = resto.unwrap_or(id);
        let maiuscola = base.strip_prefix("shift+");
        let base = maiuscola.unwrap_or(base);
        let tasto = match base {
            "del" => "\u{7f}".to_string(),
            _ => match base.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
                Some(n) => char::from_u32(0xf703 + n).map_or_else(String::new, String::from),
                None => base.to_string(),
            },
        };
        return Combinazione {
            testo: tasto.into(),
            ctrl: resto.is_some(),
            shift: maiuscola.is_some(),
        };
    }
    if mie.contains_key(&premuta) {
        return Combinazione::default();
    }
    uguale
}

/// Gives `id` the keys `nuova`; what they did before takes the ones `id` had. `false` when they
/// cannot be taken.
fn imposta(mie: &mut BTreeMap<String, String>, id: &str, nuova: &str) -> bool {
    if FISSE.contains(&nuova) || !VOCI.contains(&id) || id.is_empty() {
        return false;
    }
    let prima = attuale(mie, id);
    let altra = VOCI
        .iter()
        .find(|v| !v.is_empty() && **v != id && attuale(mie, v) == nuova);
    if let Some(altra) = altra {
        mie.insert((*altra).to_string(), prima);
    }
    mie.insert(id.to_string(), nuova.to_string());
    mie.retain(|id, k| id != k);
    true
}

/// The keys as a keyboard writes them: "Ctrl+Shift+Z".
fn scritta(k: &str, canc: &str) -> String {
    let (ctrl, k) = k.strip_prefix("ctrl+").map_or(("", k), |k| ("Ctrl+", k));
    let (shift, k) = k.strip_prefix("shift+").map_or(("", k), |k| ("Shift+", k));
    let k = if k == "del" {
        canc.to_string()
    } else {
        k.to_uppercase()
    };
    format!("{ctrl}{shift}{k}")
}

pub fn avvia(app: &MainWindow, salvate: &BTreeMap<String, String>) {
    MIE.with_borrow_mut(|m| {
        for (id, k) in salvate {
            imposta(m, id, k);
        }
    });
    let g = app.global::<Scorciatoie>();
    g.on_traduci(|testo, ctrl, shift| MIE.with_borrow(|m| traduci(m, &testo, ctrl, shift)));
    g.on_tasti(|id, canc, _| MIE.with_borrow(|m| scritta(&attuale(m, &id), &canc)).into());
    let weak = app.as_weak();
    g.on_premuta(move |testo, ctrl, shift| {
        let Some(app) = weak.upgrade() else { return };
        let Some(k) = nome(&testo, ctrl, shift) else {
            return;
        };
        let g = app.global::<Scorciatoie>();
        let id = g.get_in_ascolto();
        if MIE.with_borrow_mut(|m| imposta(m, &id, &k)) {
            g.set_in_ascolto(SharedString::default());
            cambiate(&app);
        } else {
            g.set_occupata(true);
        }
    });
    let weak = app.as_weak();
    g.on_riporta(move |id| {
        let Some(app) = weak.upgrade() else { return };
        MIE.with_borrow_mut(|m| {
            if id.is_empty() {
                m.clear();
            } else {
                imposta(m, &id, &id);
            }
        });
        cambiate(&app);
    });
    mostra(app);
}

fn cambiate(app: &MainWindow) {
    mostra(app);
    app.invoke_impostazioni_cambiate();
}

fn mostra(app: &MainWindow) {
    let g = app.global::<Scorciatoie>();
    let voci: Vec<TastoDati> = MIE.with_borrow(|m| {
        VOCI.iter()
            .map(|id| TastoDati {
                id: (*id).into(),
                cambiata: m.contains_key(*id),
            })
            .collect()
    });
    g.set_voci(ModelRc::new(VecModel::from(voci)));
    g.set_cambiate(MIE.with_borrow(|m| !m.is_empty()));
    g.set_giro(g.get_giro() + 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn premi(
        m: &BTreeMap<String, String>,
        t: &str,
        ctrl: bool,
        shift: bool,
    ) -> (String, bool, bool) {
        let c = traduci(m, t, ctrl, shift);
        (c.testo.to_string(), c.ctrl, c.shift)
    }

    #[test]
    fn keys_change_hands_and_none_is_lost() {
        let mut m = BTreeMap::new();
        assert_eq!(premi(&m, "R", false, true), ("R".into(), false, true));
        // Crop goes on K, which nothing used: R does nothing any more.
        assert!(imposta(&mut m, "r", "k"));
        assert_eq!(premi(&m, "k", false, false), ("r".into(), false, false));
        assert_eq!(premi(&m, "K", false, true), ("r".into(), false, false));
        assert_eq!(premi(&m, "r", false, false).0, "");
        // Crop takes the masks' key: they get the one it had.
        assert!(imposta(&mut m, "r", "m"));
        assert_eq!(premi(&m, "m", false, false).0, "r");
        assert_eq!(premi(&m, "k", false, false).0, "m");
        // Back to its own, and the masks to theirs.
        assert!(imposta(&mut m, "m", "m"));
        assert!(imposta(&mut m, "r", "r"));
        assert!(m.is_empty(), "{m:?}");
    }

    #[test]
    fn combinations_and_special_keys() {
        let mut m = BTreeMap::new();
        assert!(imposta(&mut m, "ctrl+shift+z", "f9"));
        assert_eq!(
            premi(&m, "\u{f70c}", false, false),
            ("z".into(), true, true)
        );
        assert!(imposta(&mut m, "del", "ctrl+d"));
        assert_eq!(premi(&m, "d", true, false).0, "\u{7f}");
        assert!(imposta(&mut m, "g", "f5"));
        assert_eq!(premi(&m, "g", false, false).0, "\u{f708}");
        // The arrows, Escape and Control alone go through; the zoom's keys are not given away.
        assert_eq!(
            premi(&m, "\u{f703}", false, true),
            ("\u{f703}".into(), false, true)
        );
        assert_eq!(nome("\u{1b}", false, false), None);
        assert_eq!(nome("\u{11}", true, false), None);
        assert!(!imposta(&mut m, "g", "ctrl++"));
        assert_eq!(scritta("ctrl+shift+z", "Del"), "Ctrl+Shift+Z");
        assert_eq!(scritta("del", "Canc"), "Canc");
    }
}
