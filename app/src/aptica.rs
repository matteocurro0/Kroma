//! Maps the UI's haptic kinds to `kroma-aptica` effects, throttling fast ticks.

use crate::ui::TipoAptico;
use kroma_aptica::Effetto;
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static ULTIMA_TACCA: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Plays one haptic effect (Android only; nothing elsewhere).
pub fn vibra(kind: TipoAptico) {
    let effetto = match kind {
        TipoAptico::Tacca => Effetto::Tacca,
        TipoAptico::Scatto
        | TipoAptico::Tocco
        | TipoAptico::InterruttoreAcceso
        | TipoAptico::InterruttoreSpento => Effetto::Scatto,
        TipoAptico::Conferma => Effetto::Conferma,
        TipoAptico::Limite => Effetto::Limite,
    };
    // Ticks while turning come fast: at most one every 30 ms, or they blur together.
    if effetto == Effetto::Tacca {
        let now = Instant::now();
        let troppo_presto = ULTIMA_TACCA.with(|t| {
            t.get()
                .is_some_and(|last| now - last < Duration::from_millis(30))
        });
        if troppo_presto {
            return;
        }
        ULTIMA_TACCA.with(|t| t.set(Some(now)));
    }
    kroma_aptica::vibra(effetto);
}
