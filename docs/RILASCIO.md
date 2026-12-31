# Rilascio

Come si pubblica una versione di Kroma e cosa contiene.

## Pacchetti

| Piattaforma | File | Note |
|---|---|---|
| Windows x64 e ARM64 | `Kroma-<versione>-windows-<arch>-setup.exe` | Installer NSIS per l'utente corrente: nessuna richiesta di amministratore. Va in `%LOCALAPPDATA%\Programs\Kroma`, con voce nel menu Start, collegamento sul desktop facoltativo e disinstallazione da Impostazioni > App. Le impostazioni (`%APPDATA%\Kroma`) e le modifiche (i file `.kroma` accanto alle foto) restano. |
| Linux x86_64 e aarch64 | `Kroma-<versione>-linux-<arch>.AppImage` | Un file solo: `chmod +x` e si apre. Compilato su Ubuntu 22.04, quindi gira sulle distribuzioni con glibc 2.35 o più recente. Vulkan e OpenGL vengono dal driver del sistema. |
| Android arm64 | `Kroma-<versione>-android-arm64.apk` | Firmato sempre con la stessa chiave: gli aggiornamenti si installano sopra la versione precedente. Android 8 o più recente. |

`SHA256SUMS.txt` accompagna i file.

## Pubblicare una versione

La versione ha quattro numeri, `A.B.C.D`: versione stabile, gruppi di funzioni, singole funzioni,
correzioni. Quando alzarli lo dice [CLAUDE.md](../CLAUDE.md#versions).

1. Scrivi cosa cambia in cima a `CHANGELOG.md`, sotto `## A.B.C.D`: diventa il testo della release.
2. Lancia `tools/nuova_versione.sh` con `gruppo`, `funzione`, `correzione` o `stabile`.
3. Se cambia il primo o il secondo numero, rifai il `README.md`, la pagina del progetto.
4. Commit e push sul ramo principale.

Da lì fa tutto GitHub: a ogni push sul ramo principale il workflow **Release** guarda la versione. Se
non è ancora uscita fa i controlli, compila i cinque pacchetti e la **pubblica subito**, senza passare
da una bozza. Se manca anche un solo pacchetto, o un controllo non passa, non esce niente, e il push
successivo riprova. Se la versione è già uscita non fa niente.

Il workflow si può anche lanciare a mano (Actions > Release > Run workflow): compila i pacchetti senza
pubblicare, e li lascia come artefatti.

### Dove sta il numero

In `Cargo.toml` (la radice). Cargo accetta solo tre numeri, quindi il quarto sta dopo un `+`:
`0.3.0+2` è la 0.3.0.2, e `0.3.0` è la 0.3.0.0. `tools/versione.sh` lo stampa intero, e così lo
mostrano l'app, i nomi dei file, il tag (`v0.3.0.2`) e la release.

Su Android sta anche in `app/android/AndroidManifest.xml`, con il `versionCode`, che cresce a ogni
versione: 100000000 più due cifre per numero (la 0.3.1.0 è `100030100`). Li cambia
`tools/nuova_versione.sh`. Il manifest è scritto per intero perché `cargo apk2` non sa chiedere ad
Android le librerie dell'NPU.

### Le librerie delle reti neurali

ONNX Runtime e quello che gli fa usare schede grafiche e NPU non stanno nel repository:
`tools/librerie_reti.py` li prende da PyPI e Maven, controlla la somma SHA-256 e li mette dove servono.
Il workflow lo fa da sé. Per un pacchetto fatto in casa:

```bash
python3 tools/librerie_reti.py android app/android/librerie
```

Senza, l'app funziona lo stesso, con le reti sul processore. Quelle di Qualcomm e NVIDIA non sono
libere: non le distribuiamo, le scarica l'app da chi le pubblica, se l'utente lo chiede.

## La chiave Android

Android installa un aggiornamento solo se è firmato con la stessa chiave dell'app installata. Quella di Kroma è nel repository, `packaging/android/kroma.keystore` (password `android`), **pubblica per scelta**: chiunque può compilare un APK che si installa sopra quello che ha, e il rilascio non ha bisogno di segreti.

Il rovescio: la firma non dice chi ha fatto un APK, perché chiunque può farne uno uguale. Scarica Kroma solo dalla pagina Releases di questo repository.

Chi distribuisce una versione sua dovrebbe cambiare l'identificativo dell'app (`package` in `app/Cargo.toml` e `app/android/AndroidManifest.xml`) e usare una chiave propria, che si crea con `tools/crea_chiave_android.sh`.

## Registro degli errori

Ogni avviso e ogni crash (con lo stack) finiscono in `registro.txt` nella cartella delle impostazioni:

- Windows: `%APPDATA%\Kroma\registro.txt`;
- Linux: `~/.config/kroma/registro.txt`;
- Android: nella cartella privata dell'app, e anche in logcat con il tag `kroma`.

Il percorso è in Impostazioni > Diagnostica; su desktop il pulsante Apri lo mostra. Il file ruota a 1 MB, tenendo la copia precedente in `registro.1.txt`. Allegalo quando segnali un problema.
