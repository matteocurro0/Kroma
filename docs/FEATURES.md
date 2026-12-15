# Kroma: feature e priorità (bozza da rivedere)

Stato: **versione dettagliata**, 2026-12-15, da rivedere insieme.
È in italiano per la revisione; per il repo pubblico la tradurremo in inglese.

## Principi

- **Solo cartelle, niente catalogo.** Kroma apre le cartelle del disco così come sono. Non c'è
  un database da importare o mantenere, né compatibilità con Lightroom.
- **Non distruttivo.** Il file RAW non viene mai modificato. Le modifiche di ogni foto stanno in
  un file accanto (per esempio `IMG_0001.CR3.kroma`), leggibile e versionato.
- **Stesso risultato ovunque.** Una foto modificata sul PC si apre sul telefono con esattamente le
  stesse modifiche e lo stesso aspetto. Il file delle modifiche registra la versione della
  pipeline, come la "process version" di Lightroom, così un aggiornamento non cambia le foto già
  fatte.
- **Prestazioni prima di tutto.** Sviluppo sulla GPU (wgpu), anteprima in tempo reale a 60+ fps.
  Il prototipo lo ha confermato su Android.
- **Piattaforme:** Windows x64 e ARM64, Linux x64 e ARM64, Android. Almeno 7 lingue.

## Cosa comporta "solo cartelle"

- **Cache locale, non catalogo.** Miniature e anteprime vanno in una cache rigenerabile, per
  navigare velocemente le cartelle grandi. Se la cancelli, non perdi nulla.
- **Valutazioni nel file accanto.** Stelle, bandierine ed etichette colore si salvano lì.
- **Ricerca su tutto l'archivio**, tramite un **indice locale** (cache) costruito dai file delle
  modifiche e dai metadati EXIF delle cartelle aggiunte. Non è un catalogo: se lo cancelli si
  ricostruisce da solo, e la verità resta sempre nei file accanto alle foto.
- **XMP standard:** stelle, etichette e parole chiave si scrivono anche in XMP, così altri
  programmi le vedono.

## Sync e remote edit

Sono due funzioni distinte, come le hai descritte.

### Nodo principale
Il PC è il **nodo principale**: possiede gli originali e la versione di riferimento delle
modifiche. Gli altri dispositivi lavorano su copie.

### Sync
- **Solo le cartelle scelte.** Per ogni cartella si sceglie se il telefono riceve i **RAW
  originali** o **versioni ridotte** (più leggere, ma comunque modificabili).
- **Copia locale:** il dispositivo secondario tiene una copia delle cartelle sincronizzate e ci
  lavora anche offline.
- **Propagazione delle differenze:** ogni modifica viene salvata come differenza e propagata agli
  altri dispositivi. I RAW non cambiano mai, quindi si copiano una sola volta; poi viaggiano solo
  i file delle modifiche, che sono piccoli.
- **Cronologia come serie di operazioni:** le modifiche sono salvate come sequenza di operazioni,
  non come stato finale. Così due modifiche fatte offline su dispositivi diversi si possono
  unire, e i conflitti veri (lo stesso cursore cambiato in due posti) si mostrano all'utente
  invece di essere persi.
- **Fine del sync:** quando si chiude il sync di una cartella, le modifiche tornano sul nodo
  principale e le copie sugli altri dispositivi vengono cancellate.
- **Conseguenza tecnica:** le modifiche devono essere indipendenti dalla risoluzione
  (coordinate normalizzate, maschere salvate come forme e tratti, non come pixel). Così quello
  che fai su una versione ridotta vale identico sull'originale.

### Remote edit
- **Collegamento al PC:** il telefono si collega al volo al PC, che deve essere acceso con Kroma
  aperto, e sfoglia le sue cartelle senza averle in locale.
- **Lo sviluppo lo fa il PC** con la sua GPU: il telefono manda i movimenti dei cursori e riceve
  l'anteprima. È la scelta di partenza; la modalità in cui il telefono scarica il RAW e lo
  sviluppa da sé si valuterà dopo.
- **Salvataggio sul PC:** le modifiche finiscono nel file accanto alla foto, sul PC.

### In comune
- **Associazione dei dispositivi:** una volta sola, per esempio con un QR code mostrato sul PC.
- **Cifratura end-to-end** tra i dispositivi associati.
- **Rete:** per ora **solo rete di casa**, con ricerca automatica dei dispositivi. L'accesso da
  fuori casa si valuterà dopo.

## Feature in dettaglio

Legenda della colonna **Tu**: ★ = fa parte del tuo flusso di lavoro quotidiano in Lightroom,
☆ = lo usi ogni tanto. La colonna **Ver.** indica la versione in cui arriva.

### Il tuo flusso di oggi, e dove arriva in Kroma

| Passo | Ver. |
|---|---|
| Esposizione, luci, ombre, struttura | 0.1 |
| Ritaglio | 0.1 |
| Curve, color grading (luci, medi, ombre) | 0.1 / 0.2 |
| Rimozione polvere | 0.2 |
| Denoise AI | 1.0 |
| Cancellare oggetti (AI) | 1.0 |
| Modifica ed esportazione HDR | 1.0 |

Denoise AI, rimozione AI e HDR sono nel tuo uso quotidiano ma arrivano nella 1.0, come hai
deciso. Fino ad allora Kroma non sostituisce Lightroom per tutto il flusso: l'ordine delle
versioni si può rivedere se preferisci arrivarci prima.

### Formati

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| RAW | Tutti i formati che supporta LightCraft tramite `craft-raw`: DNG (anche JPEG XL), CR2, CR3, CRW, NEF/NRW, ARW/SR2/SRF, RAF (anche X-Trans), RW2/RWL, ORF, PEF, SRW, MRW, ERF, MEF, 3FR/FFF, Kodak DCS520C. Stessi limiti di `craft-raw` (per esempio niente NEF High Efficiency né SRW compressi) | 0.1 | ★ (Canon 200D: CR2) |
| Altri formati in ingresso | JPEG, PNG, TIFF | 0.1 | |
| Esportazione SDR | JPEG, PNG, TIFF a 16 bit; sRGB, Display P3, Adobe RGB; ridimensionamento, qualità, nitidezza in uscita, metadati sì/no | 0.1 | ★ |
| Esportazione HDR | JPEG con gain map (Ultra HDR / ISO 21496-1), AVIF HDR, JPEG XL HDR | 1.0 | ★ |
| Esportazione in blocco | Più foto in coda, con preset di esportazione | 0.1 | ★ |

### Navigazione e organizzazione

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Cartelle | Aggiungere e sfogliare cartelle; griglia di miniature; vista singola; zoom 100% e oltre | 0.1 | ★ |
| Confronto | Prima/dopo affiancato o a tendina | 0.1 | |
| Valutazioni | Stelle, bandierine, etichette colore; scorciatoie da tastiera; gesti su touch | 0.1 | |
| Filtri | Per stelle, bandierina, etichetta, fotocamera, obiettivo, data | 0.1 | |
| Ricerca su tutto l'archivio | Tramite l'indice locale (vedi sopra) | 0.2 | |
| XMP | Stelle, etichette e parole chiave scritte anche in XMP standard | 0.2 | |
| Parole chiave | Aggiungere e cercare parole chiave | 0.2 | |

### Regolazioni globali

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Bilanciamento del bianco | Temperatura, tinta, preset, contagocce | 0.1 | |
| Tono | Esposizione, contrasto, luci, ombre, bianchi, neri | 0.1 | ★ |
| Presenza | Struttura, chiarezza, foschia, vividezza, saturazione | 0.1 | ★ |
| Curve | Parametrica e a punti; RGB e per canale | 0.1 | ☆ |
| Colore per tinta | HSL / colore su 8 tinte | 0.1 | |
| Color grading | Ombre, medi, luci e globale, con fusione e bilanciamento | 0.2 | ☆ |
| Effetti | Vignettatura creativa, grana | 0.2 | |
| Calibrazione | Profilo fotocamera e calibrazione dei primari | 0.2 | |
| Bianco e nero | Conversione con mix per canale | 0.2 | |

### Geometria e ottica

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Ritaglio | Proporzioni libere e fisse, guide, raddrizzamento automatico e a mano, rotazione, capovolgimento | 0.1 | ★ |
| Correzioni obiettivo | Distorsione, vignettatura, aberrazione cromatica, da profili (fonte e licenza dei profili da verificare) | 0.2 | |
| Trasformazione | Correzione prospettiva verticale e orizzontale | dopo 1.0 | |

### Dettaglio e ritocco

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Nitidezza | Quantità, raggio, dettaglio, maschera | 0.2 | |
| Riduzione rumore classica | Luminanza e colore, senza AI | 0.2 | |
| Rimozione macchie | Clona e correggi, per polvere e piccoli difetti | 0.2 | ★ |
| Visualizza macchie | Vista ad alto contrasto per trovare la polvere del sensore | 0.2 | ★ |
| Denoise AI | Rete neurale sul RAW, sul dispositivo, nessun cloud | 1.0 | ★ |
| Rimozione AI | Cancellare oggetti con riempimento generativo, sul dispositivo | 1.0 | ★ |

### Maschere

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Maschere manuali | Pennello, lineare, radiale; intervallo di luminanza e di colore; somma, sottrazione, intersezione | 0.2 | |
| Maschere AI | Soggetto, cielo, persona, sfondo | 1.0 | |

Le maschere sono salvate come forme e tratti in coordinate normalizzate, mai come pixel
(vedi la sezione sul sync).

### HDR

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Modifica HDR | Anteprima su schermo HDR con luci oltre il bianco SDR; controllo dell'intervallo HDR; anteprima di come appare su schermi SDR | 1.0 | ★ |
| Esportazione HDR | Vedi "Formati" | 1.0 | ★ |
| Unione HDR | Più scatti a esposizioni diverse in un unico file lineare, con allineamento e rimozione dei fantasmi | 1.0 | |

### Flusso di lavoro

| Funzione | Descrizione | Ver. | Tu |
|---|---|---|---|
| Annulla e ripristina | Illimitato, con cronologia visibile | 0.1 | |
| Copia e incolla impostazioni | Tutte o solo alcune, su più foto | 0.1 | |
| Preset | Preset utente per sviluppo ed esportazione | 0.1 | |
| Istogramma | Dal vivo, con avviso di luci e ombre tagliate | 0.1 | |
| Copie virtuali e snapshot | Più versioni della stessa foto | dopo 1.0 | |

### Sync e remote edit

| Funzione | Descrizione | Ver. |
|---|---|---|
| Associazione dispositivi | QR code, connessione cifrata, rete di casa | 0.3 |
| Sync | Come descritto sopra | 0.3 |
| Remote edit | Come descritto sopra | 0.3 |

### Interfaccia

| Funzione | Descrizione | Ver. |
|---|---|---|
| Layout adattivo | Pannello laterale su schermi larghi, pannello in basso su telefono | 0.1 |
| Gesti | Pizzico per lo zoom, trascinamento, doppio tocco per reimpostare un cursore | 0.1 |
| Tastiera | Scorciatoie su desktop | 0.1 |
| Lingue | 8 lingue (vedi "Lingue") | 0.1 |
| Tema | Scuro (chiaro dopo la 1.0) | 0.1 |

### Dopo la 1.0 (idee, non decise)

- Unione panorama (LightCraft ha già un modulo di merge).
- Trasformazione prospettica, copie virtuali, snapshot.
- Watermark in esportazione, stampa.
- Lingue da destra a sinistra (arabo, urdu) quando Slint le supporta.

## Rischi tecnici da verificare con prototipi

1. **Modifica HDR sullo schermo — risolto.** Stato al 2026-12-15:
   - *Stadio 1 (solo GPU), Android, Adreno 750:* **HDR funzionante** in HDR10/PQ
     (`Bt2100Pq`, `Rgb10a2Unorm`), verificato a occhio con `prototype-hdr`. HLG rende tutto
     molto scuro e scRGB (`ExtendedSrgbLinear`, `Rgba16Float`) non dà effetto HDR, anche se lo
     schermo li dichiara entrambi. Su Android wgpu non riporta luminosità né margine HDR
     dello schermo: andranno letti dalle API Android (da verificare).
   - *Stadio 1, Windows (ARM64, Adreno X1-85, DX12):* **HDR funzionante** sia in scRGB
     (`ExtendedSrgbLinear`, `Rgba16Float`) sia in PQ (`Rgb10a2Unorm`); qui wgpu riporta anche i
     dati dello schermo (picco 1623 nit, bianco SDR 100 nit, margine 16,2×).
   - *Stadio 1, Linux (NVIDIA RTX 3080, Vulkan):* la superficie offre solo PQ
     (`Rgb10a2Unorm`) come modalità HDR; effetto visibile ancora da confermare.
   - *Conseguenza:* **PQ a 10 bit è la modalità comune a tutte le piattaforme provate** e
     diventa l'uscita HDR di riferimento di Kroma; scRGB resta un'opzione su Windows. Dove
     l'HDR non è disponibile, ripiego SDR.
   - *Stadio 2 (con l'interfaccia):* Slint 1.19.1 disegna la finestra solo a 8 bit, ma espone
     `FemtoVGWGPURenderer::render_to_texture`, che disegna l'interfaccia in una texture nostra.
     Piano: Kroma gestisce la finestra e la superficie HDR, Slint disegna l'interfaccia in una
     texture SDR, e un passaggio finale nostro unisce foto HDR e interfaccia e codifica in PQ.
     Costo: con una piattaforma Slint nostra va gestito a mano l'input (tocco, mouse, tastiera,
     tastiera su schermo di Android). Prototipo: `prototype-hdr-ui`.
   - *Esito stadio 2 (2026-12-15):* **funziona** su Android (HDR e tastiera su schermo) e su
     Linux (HDR e input), verificato sui dispositivi dell'autore. Windows non provato con
     l'interfaccia (la sonda HDR dello stadio 1 funzionava).
   - *Decisione:* Kroma usa una piattaforma Slint propria. Gestisce finestra e superficie
     HDR, Slint disegna l'interfaccia in una texture e il passaggio finale di Kroma compone e
     codifica in PQ (SDR dove l'HDR manca).
2. **Matrici colore delle fotocamere.** `craft-raw` non include tabelle colore per fotocamera:
   da verificare come le ottiene LightCraft, prima di integrare i decoder.
3. **Modelli AI sul dispositivo** (denoise, rimozione, maschere): quali modelli, con quale
   licenza, e se girano abbastanza veloci su Android.
4. **Profili degli obiettivi:** fonte e licenza compatibili con MIT/Apache.

## Esplicitamente escluso
- Catalogo e database delle foto.
- Importazione di cataloghi, modifiche o maschere da Lightroom.
- Cloud di terze parti obbligatorio.

## Lingue

Criterio: coprire più persone possibile, più l'italiano. Fonte: Ethnologue 2026, parlanti totali (madrelingua +
seconda lingua), dalla tabella di Wikipedia "List of languages by total number of speakers".

| Lingua | Milioni di parlanti | In Kroma |
|---|---|---|
| Inglese | 1.493 | Sì (lingua di riferimento) |
| Cinese mandarino | 1.183 | Sì (caratteri semplificati) |
| Hindi | 611 | Sì |
| Spagnolo | 561 | Sì |
| Arabo standard | 335 | Non ancora: si scrive da destra a sinistra |
| Francese | 334 | Sì |
| Bengali | 274 | Sì |
| Portoghese | 269 | Sì |
| Indonesiano | 255 | Prossima candidata |
| Urdu | 246 | Non ancora: si scrive da destra a sinistra |
| Russo | 210 | Prossima candidata |
| Italiano | 66 | Sì (aggiunta per scelta, oltre alle più parlate) |

- **Destra a sinistra:** Slint 1.19 non rovescia ancora i layout (richiesta aperta:
  slint-ui/slint#2294). Arabo e urdu entrano quando lo supporterà.
- **Scritture complesse:** Slint impagina il testo con parley + harfrust (versione Rust di
  HarfBuzz). Hindi, bengali e cinese sono stati provati nel prototipo e appaiono corretti;
  serve comunque la conferma di un madrelingua.
- **Traduzioni dentro l'eseguibile:** i file `.po` vengono compilati nel programma (traduzioni
  "bundled" di Slint), senza la libreria C gettext. Così funziona uguale su Windows, Linux e
  Android.

## Domande aperte

1. **Ordine delle versioni:** va bene che denoise AI, rimozione AI e HDR, che usi ogni giorno,
   arrivino nella 1.0, o preferisci anticiparne qualcuno?
