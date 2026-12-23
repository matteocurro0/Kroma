# Kroma: roadmap

Stato al 23 dicembre 2026. Le feature e le loro versioni vengono da `docs/FEATURES.md` e dal
catalogo condiviso ("Kroma – catalogo feature"); qui sono messe in ordine di lavoro, con lo
stato vero del codice. Una voce è **fatta** solo se funziona nell'app ed è stata provata.

## Dove siamo: 0.1

Il codice della 0.1 è tutto scritto: Kroma apre le foto, le sviluppa, salva le modifiche,
ritaglia, esporta e ha i pacchetti di installazione. Quello che manca è la prova sul campo:
qui sotto, per ogni voce, cosa è provato e dove, e cosa no. Le prove senza nota sono fatte su
Linux (finestra virtuale, sviluppo sulla CPU) e sui file di esempio CR2 (200D), RAF (X-T3),
ARW (A7 III) e NEF (D750).

Provato da te su Linux (23 dicembre): la foto sviluppata sulla GPU vera e l'HDR nell'app.

Da provare su hardware vero, prima di chiamarla 0.1:
- la fluidità in 4K HDR a schermo intero: l'anteprima ora resta sulla GPU, ma i fotogrammi al secondo si misurano solo su una scheda vera;
- i controlli a barra sul telefono (provati in una finestra stretta, non con le dita);
- Windows: sviluppo sulla GPU e HDR (scRGB o PQ);
- Android sul tuo telefono: la versione con le correzioni (foto sulla GPU, simboli disegnati, interruttore HDR) e l'HDR;
- il pizzico per lo zoom su un telefono vero;
- la finestra di scelta cartelle su Windows e il portale XDG su Linux;
- l'installer di Windows (costruito e controllato nel contenuto, non eseguito);
- un aggiornamento dell'APK sopra il precedente, con la chiave di rilascio.

## 0.1: sostituisce Lightroom per lo sviluppo di tutti i giorni

Ancora da confrontare con Lightroom: la resa delle regolazioni, a partire da Alteluci, debole sulle
scene poco contrastate.

Obiettivo: apri una cartella di CR2 della 200D, sviluppi, ritagli, esporti, e le modifiche
restano. Il motore di sviluppo è quello di LightCraft (MIT/Apache, vedi NOTICE), usato come
libreria.

1. **Lettura RAW**
   - ✅ Tutti i formati del motore: DNG, CR2, CR3, NEF, ARW, RAF (X-Trans), ORF, RW2, PEF e gli altri; più JPEG, PNG, TIFF, HEIC, AVIF, JPEG XL, WebP in ingresso. Provati su file veri: CR2, RAF, ARW, NEF.
   - ✅ Demosaicizzazione, colore della fotocamera e orientamento EXIF dal motore.
2. ✅ **Pipeline colore:** scena lineare, spazio di lavoro a gamma ampia, trasformazione verso lo schermo (dal motore).
3. **Cartelle e libreria**
   - ✅ Cartelle scelte e ricordate, griglia di miniature con cache su disco (anteprima incorporata subito, poi sviluppata), apertura e frecce per scorrere, caricamento in background.
   - ✅ Zoom al 100 % con i pixel veri a piena risoluzione, trascinamento, tasto Z, rotellina.
   - ✅ Android: accesso a tutti i file dalle impostazioni di sistema e scelta cartella dentro l'app (provato sull'emulatore Android 15). Lo Storage Access Framework richiede codice Java che il pacchetto nativo non ha: rimandato.
4. ✅ **Modifiche salvate:** file `.kroma` accanto alla foto, scritto a ogni modifica; annulla e ripristina con cronologia (Ctrl+Z, Ctrl+Shift+Z). Da fare: la cronologia come lista visibile.
5. ✅ **Regolazioni globali:** luce (esposizione, contrasto, luci, ombre, bianchi, neri), bilanciamento del bianco in Kelvin per i RAW, presenza (texture, chiarezza, foschia, vividezza, saturazione, bianco e nero), curva parametrica e a punti, colore per tinta (HSL, 8 tinte), dettaglio (nitidezza, riduzione rumore), ottica (profilo obiettivo, aberrazione cromatica, distorsione, vignettatura); istogramma dal vivo e avviso di luci e ombre tagliate (tasto J).
6. ✅ **Ritaglio:** proporzioni (libera, originale, 1:1, 4:5, 3:2, 16:9…), scambio verticale/orizzontale, guide, raddrizzamento manuale e automatico, rotazione di 90°, rifletti.
7. ✅ **Esportazione SDR:** JPEG, PNG, TIFF a 16 bit; sRGB, Display P3, Adobe RGB con profilo ICC; lato lungo; metadati; esportazione in blocco con coda, avanzamento e preset salvati.
8. ✅ **Flusso di lavoro:** stelle, bandierine, etichette colore, filtri; copia e incolla delle impostazioni; preset di sviluppo (quelli del motore e i tuoi); confronto prima/dopo (tasto `\`). Da fare: i nomi dei preset del motore sono solo in inglese.
9. **Comandi:** ✅ scorciatoie da tastiera; ✅ vibrazione sugli scatti delle barre; pizzico per lo zoom scritto ma provato solo sull'emulatore.
10. **HDR nell'app**
    - ✅ Desktop: finestra propria con superficie PQ o scRGB; la foto (sviluppata in virgola mobile quando ha l'HDR acceso, interruttore HDR nella sezione Luce) sta sotto l'interfaccia, che resta al bianco SDR. Si accende in Impostazioni > HDR display e vale dal riavvio. Provato sul tuo schermo HDR su Linux; Windows da provare.
    - ✅ Android: la stessa finestra, con l'interfaccia disegnata da Skia; margini di barre, notch e tastiera letti dal sistema. Provata sull'emulatore Android 15 in PQ (libreria, apertura del CR2, alone, mezzaluna, ritorno dall'app in pausa); da provare sul tuo telefono.
11. **Rilascio**
    - ✅ Workflow **Release** su tag `v*`: installer Windows x64 e ARM64, AppImage Linux x86_64 e aarch64, APK firmato, checksum, release in bozza. Vedi `docs/RILASCIO.md`.
    - ✅ APK firmato con una chiave stabile: la chiave sta nei secret del repository e serve crearla una volta (`tools/crea_chiave_android.sh`).
    - ✅ Registro degli errori con i crash: `registro.txt` nella cartella delle impostazioni.

## 0.2: il resto degli strumenti classici

- Color grading (ombre, medi, luci, globale), effetti (vignettatura, grana), calibrazione, bianco e nero.
- Correzioni obiettivo da profili (fonte e licenza da verificare).
- Nitidezza, riduzione rumore classica.
- Rimozione macchie con la vista per trovare la polvere: è nel tuo flusso di ogni giorno.
- Maschere manuali: pennello, lineare, radiale, intervallo di luminanza e colore.
- Ricerca su tutto l'archivio (indice locale ricostruibile), XMP, parole chiave.
- Import dei preset di Lightroom.

## 0.3: più dispositivi

- Associazione con QR code, connessione cifrata, solo rete di casa.
- Sync delle cartelle scelte, con RAW ridotti od originali.
- Remote edit: il PC fa da nodo principale e sviluppa per il telefono.

## 1.0: completa

- Modifica ed esportazione HDR: JPEG con gain map (Ultra HDR / ISO 21496-1), AVIF, JPEG XL; unione HDR con allineamento e rimozione dei fantasmi.
- AI sul dispositivo: denoise sul RAW, rimozione di oggetti, maschere AI (soggetto, cielo, persona, sfondo).
- Strumenti **Intelligenti** dalla tua visione:
  - cursore Migliora;
  - "impara il mio stile";
  - assistente di ritaglio;
  - generatore di LUT da una foto;
  - nitidezza avanzata;
  - compressione della gamma dinamica in 3 zone.
- Strumenti **Esperimento** in prova.
- Le idee ispirate a Luminar (righe 147–165 del catalogo) hanno la versione ancora vuota: vanno assegnate insieme.
- Traduzioni riviste da madrelingua; prestazioni misurate su telefoni di fascia media.

## Dopo la 1.0

- Scatto collegato, video, batteria, controllo da un assistente AI (MCP), riga di comando.
- Plugin, accessibilità completa, penna con pressione, accesso fuori casa.
- Panorama, prospettiva, copie virtuali e snapshot, watermark, stampa.
- Tema chiaro, lingue da destra a sinistra.

## Prossimo passo

Chiudere il punto 1 (JPEG/PNG/TIFF), poi il punto 2, la pipeline colore vera, e il 3,
cartelle e libreria, che porta l'apertura delle foto anche su Android.
