# Kroma: feature e priorità (bozza da rivedere)

Stato: **approvata come base**, 2026-12-15. La versione dettagliata di ogni funzione verrà dopo.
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

## Feature per versione

### 0.1: primo editor usabile
- **Navigazione:** aprire una cartella, griglia di miniature, vista singola, zoom 100%,
  confronto prima/dopo.
- **Decodifica RAW:** i formati di `craft-raw` (DNG, CR2/CR3, NEF, ARW, RAF, RW2, ORF, PEF e
  altri), più JPEG, PNG e TIFF.
- **Pannello Base:** bilanciamento del bianco (temperatura, tinta, preset e contagocce),
  esposizione, contrasto, luci, ombre, bianchi, neri, vividezza, saturazione.
- **Presenza:** texture, chiarezza, rimozione foschia.
- **Colore:** curva dei toni (parametrica e a punti, RGB e per canale), HSL e colore per 8
  tinte.
- **Geometria:** ritaglio, raddrizzamento, rotazione e capovolgimento.
- **Strumenti di lettura:** istogramma dal vivo e avviso di luci e ombre tagliate.
- **Flusso di lavoro:** annulla e ripristina, cronologia, copia e incolla delle impostazioni,
  preset utente.
- **Organizzazione:** stelle, bandierine, etichette colore e filtri sulla cartella.
- **Esportazione:** JPEG, TIFF a 16 bit e PNG; sRGB, Display P3 e Adobe RGB; ridimensionamento;
  esportazione in blocco.
- **Lingue:** le 7 più parlate al mondo che Slint sa già gestire (inglese, cinese semplificato,
  hindi, spagnolo, francese, bengali, portoghese), più l'italiano (vedi "Lingue" più sotto).

### 0.2: regolazioni locali e dettaglio
- **Maschere manuali:** pennello, filtro lineare e radiale, intervallo di luminanza e di colore.
  Si possono combinare (somma, sottrazione, intersezione).
- **Ritocco:** rimozione macchie con clona e correggi (non AI).
- **Dettaglio:** nitidezza e riduzione rumore classica (non AI).
- **Correzioni obiettivo:** distorsione, vignettatura, aberrazione cromatica. Da dove prendere i
  profili degli obiettivi e con quale licenza è da verificare.
- **Effetti:** color grading (ombre, mezzitoni, luci), vignettatura creativa, grana.
- **Calibrazione:** profili fotocamera e calibrazione.

### 0.3: sync e remote edit
- Associazione dei dispositivi, sync delle cartelle, remote edit, risoluzione dei conflitti.

### 1.0: funzioni AI e HDR
- **Unione HDR** da più scatti a esposizioni diverse, su tutte le piattaforme (Android
  compreso). Essenziale per la 1.0.
- **Maschere AI:** soggetto, cielo, persona, sfondo.
- **Denoise AI.**
- **Altre funzioni AI**, da definire: per esempio rimozione di oggetti generativa, ingrandimento
  o regolazione automatica.
- **Modelli sul dispositivo:** nessun cloud; i modelli si scaricano a parte.

### Dopo la 1.0 (idee, non decise)
- Unione panorama (LightCraft ha già un modulo di merge).
- Copie virtuali, snapshot.
- Watermark in esportazione, stampa.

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

1. **Versione dettagliata** di ogni funzione: da fare dopo lo scheletro del progetto.
