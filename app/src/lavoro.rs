//! Where the neural networks work: threads of their own, with room to spare.

/// Enough for the deepest network, whatever the system gives by default.
const PILA: usize = 16 << 20;

/// Runs `f` on a thread named `kroma-<nome>`, which crash reports show. On Android a thread takes
/// the priority of the one that starts it, and the UI's is above everything: here it goes back to
/// the normal one, so the app stays smooth meanwhile.
pub fn rete(nome: &'static str, f: impl FnOnce() + Send + 'static) {
    let filo = std::thread::Builder::new()
        .name(format!("kroma-{nome}"))
        .stack_size(PILA)
        .spawn(move || {
            crate::registro::annota(&format!("{nome}: starts"));
            kroma_android::priorita_normale();
            f();
            crate::registro::annota(&format!("{nome}: found"));
        });
    if let Err(e) = filo {
        avviso!("cannot start {nome}: {e}");
    }
}
