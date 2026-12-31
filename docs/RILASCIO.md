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

1. Aggiorna `version` in `Cargo.toml` (la radice) e la data in `packaging/linux/io.github.matteocurro0.kroma.metainfo.xml`. Il `versionCode` di Android deriva dalla versione e deve solo crescere.
2. Crea il tag e mandalo su GitHub: `git tag v0.2.1 && git push origin v0.2.1`.
3. Il workflow **Release** compila tutto e prepara una release in bozza con i file. Controllala, poi pubblicala dalla pagina Releases.

Il workflow si può anche lanciare a mano (Actions > Release > Run workflow): compila i pacchetti senza creare la release, e li lascia come artefatti.

## La chiave Android

Android installa un aggiornamento solo se è firmato con la stessa chiave dell'app installata. Quella di Kroma è nel repository, `packaging/android/kroma.keystore` (password `android`), **pubblica per scelta**: chiunque può compilare un APK che si installa sopra quello che ha, e il rilascio non ha bisogno di segreti.

Il rovescio: la firma non dice chi ha fatto un APK, perché chiunque può farne uno uguale. Scarica Kroma solo dalla pagina Releases di questo repository.

Chi distribuisce una versione sua dovrebbe cambiare l'identificativo dell'app (`package` in `app/Cargo.toml`) e usare una chiave propria, che si crea con `tools/crea_chiave_android.sh`.

## Registro degli errori

Ogni avviso e ogni crash (con lo stack) finiscono in `registro.txt` nella cartella delle impostazioni:

- Windows: `%APPDATA%\Kroma\registro.txt`;
- Linux: `~/.config/kroma/registro.txt`;
- Android: nella cartella privata dell'app, e anche in logcat con il tag `kroma`.

Il percorso è in Impostazioni > Diagnostica; su desktop il pulsante Apri lo mostra. Il file ruota a 1 MB, tenendo la copia precedente in `registro.1.txt`. Allegalo quando segnali un problema.
