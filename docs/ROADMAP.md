# Kroma: roadmap

Stato al 16 dicembre 2026. Le feature e le loro versioni vengono da `docs/FEATURES.md` e dal
catalogo condiviso ("Kroma – catalogo feature"); qui sono messe in ordine di lavoro, con lo
stato vero del codice. Una voce è **fatta** solo se funziona nell'app ed è stata provata.

## Dove siamo: fondamenta (0.0.x)

Fatto:
- Stack Rust + wgpu 30 + Slint 1.19, build e CI per Windows x64 e ARM, Linux x64 e ARM, Android.
- HDR: prototipi a due stadi provati sui tuoi tre schermi (Android PQ, Windows scRGB e PQ, Linux PQ). **Non ancora nell'app.**
- Formato delle modifiche (`kroma-edit`): registro di operazioni accanto alla foto, unione senza conflitti silenziosi, scrittura atomica.
- Design system "Alone" in Slint: tema, ghiere, mezzaluna del telefono, pannelli di vetro, righello, logo, caratteri inclusi per 8 lingue.
- Alone calcolato sulla GPU una volta per modifica: alone sfocato, colori dominanti o neutro, a scelta dell'utente.
- Pagina Impostazioni con preferenze salvate.
- Icone su tutte le piattaforme (exe, finestra, Linux .desktop, Android adattiva), nome nel launcher, zone sicure su Android.
- Sviluppo GPU di base: esposizione, contrasto, luci, ombre, temperatura, tinta, saturazione.

Manca, ed è il motivo per cui oggi Kroma è ancora una dimostrazione:
- **Non apre foto.** Mostra solo una scena di prova sintetica.
- Le modifiche non si salvano: il formato esiste ma l'interfaccia non lo usa ancora.
- Nessuna libreria, nessuna esportazione, nessun annulla.

## 0.1: sostituisce Lightroom per lo sviluppo di tutti i giorni

Obiettivo: apri una cartella di CR2 della 200D, sviluppi, ritagli, esporti, e le modifiche
restano. In ordine di lavoro:

1. **Lettura RAW**
   - ✅ Integrazione di `craft-raw` (MIT/Apache, vedi NOTICE). Provati CR2 (200D), RAF (X-T3, X-Trans), ARW (A7 III), NEF (D750); gli altri formati della lista sono attivi ma non ancora provati su file veri.
   - ✅ Demosaicizzazione sulla GPU (Malvar-He-Cutler per Bayer, media dei vicini per X-Trans), matrici colore di 52 fotocamere, orientamento EXIF.
   - ✅ Apertura nell'app da desktop: pulsante Apri (Ctrl+O) e riga di comando, errori spiegati. Su Android arriva con le cartelle (punto 3).
   - Da fare: JPEG, PNG e TIFF in ingresso; demosaicizzazione X-Trans più nitida; matrici per le fotocamere fuori tabella (oggi una generica, es. Nikon D750).
2. **Pipeline colore vera:** scena lineare → spazio di lavoro → schermo; profilo fotocamera di base.
3. **Cartelle e libreria**
   - Aggiungere cartelle, griglia di miniature con cache, vista singola, zoom 100 % e oltre, caricamento in background.
   - Su Android: accesso alle cartelle con i permessi di sistema (Storage Access Framework).
4. **Modifiche salvate:** l'interfaccia scrive nel file `.kroma` accanto alla foto; annulla e ripristina illimitati con cronologia.
5. **Regolazioni globali complete:** bianchi, neri, struttura, chiarezza, foschia, vividezza; curve parametriche e a punti; colore per tinta (HSL); istogramma dal vivo con avviso di luci e ombre tagliate.
6. **Ritaglio:** proporzioni, guide, raddrizzamento automatico e manuale, rotazione.
7. **Esportazione SDR**
   - JPEG, PNG e TIFF a 16 bit; sRGB, Display P3, Adobe RGB; ridimensionamento.
   - Esportazione in blocco con coda e preset.
8. **Flusso di lavoro:** stelle, bandierine ed etichette; filtri; copia e incolla delle impostazioni; preset di sviluppo; confronto prima/dopo.
9. **Comandi:** scorciatoie da tastiera, pizzico per lo zoom, vibrazione sugli scatti della mezzaluna.
10. **HDR nell'app:** portare il compositore del prototipo a due stadi, così la foto si vede in HDR sotto l'interfaccia.
11. **Rilascio:**
    - APK firmato con una chiave stabile, così gli aggiornamenti si installano sopra;
    - installer Windows;
    - pacchetto Linux (AppImage o Flatpak);
    - registro degli errori.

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
