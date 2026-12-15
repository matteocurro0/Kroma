# Kroma: feature e priorità (bozza da rivedere)

Stato: **bozza**, 2026-12-15. Va rivista prima di creare lo scheletro del progetto.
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
- **Ricerca limitata.** Si filtra dentro la cartella aperta (stelle, etichette, fotocamera,
  obiettivo). Una ricerca su tutto l'archivio è da decidere (vedi le domande in fondo).

## Sync e remote edit

Sono due funzioni distinte, come le hai descritte.

### Sync
- **Copia locale ovunque:** ogni dispositivo associato tiene una copia locale delle cartelle
  sincronizzate, RAW compresi.
- **Propagazione delle differenze:** ogni modifica viene salvata come differenza e propagata agli
  altri dispositivi. I RAW non cambiano mai, quindi si copiano una sola volta; poi viaggiano solo
  i file delle modifiche, che sono piccoli.
- **Cronologia come serie di operazioni:** le modifiche sono salvate come sequenza di operazioni,
  non come stato finale. Così due modifiche fatte offline su dispositivi diversi si possono
  unire, e i conflitti veri (lo stesso cursore cambiato in due posti) si mostrano all'utente
  invece di essere persi.

### Remote edit
- **Collegamento al PC:** il telefono si collega al volo al PC, che deve essere acceso con Kroma
  aperto. Sfoglia le cartelle del PC senza averle in locale e carica i file al momento.
- **Salvataggio sul PC:** le modifiche finiscono nel file accanto alla foto, sul PC.
- **Dove avviene lo sviluppo:** è una domanda aperta (vedi in fondo).

### In comune
- **Associazione dei dispositivi:** una volta sola, per esempio con un QR code mostrato sul PC.
- **Cifratura end-to-end** tra i dispositivi associati.
- **Rete:** sulla rete di casa funziona subito. Fuori casa serve un modo per raggiungere il PC
  (domanda aperta).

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
- **Lingue:** 7 lingue (proposta: italiano, inglese, spagnolo, francese, tedesco, portoghese,
  giapponese).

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

### 1.0: funzioni AI
- **Maschere AI:** soggetto, cielo, persona, sfondo.
- **Denoise AI.**
- **Altre funzioni AI**, da definire: per esempio rimozione di oggetti generativa, ingrandimento
  o regolazione automatica.
- **Modelli sul dispositivo:** nessun cloud; i modelli si scaricano a parte.

### Dopo la 1.0 (idee, non decise)
- Unione panorama e HDR (LightCraft ha già un modulo di merge).
- Copie virtuali, snapshot.
- Watermark in esportazione, stampa.

## Esplicitamente escluso
- Catalogo e database delle foto.
- Importazione di cataloghi, modifiche o maschere da Lightroom.
- Cloud di terze parti obbligatorio.

## Domande aperte

1. **Remote edit, dove avviene lo sviluppo?**
   (a) Il telefono scarica il RAW dal PC e lo sviluppa da sé: funziona anche se la connessione è
   lenta dopo il caricamento, ma ogni foto va scaricata intera.
   (b) Il PC sviluppa con la sua GPU e manda al telefono solo l'anteprima: istantaneo con foto
   pesanti, ma serve una connessione stabile.
   Si possono avere entrambi; per partire ne scelgo uno.
2. **Sync e remote edit fuori casa:** basta la rete di casa, oppure serve raggiungere il PC da
   fuori? Le opzioni sono una VPN tua (per esempio Tailscale) oppure un server di inoltro, che è
   più lavoro e va ospitato da qualche parte.
3. **Sync, quali cartelle:** tutte le cartelle o solo quelle scelte? Sul telefono, i RAW interi o
   anche solo versioni ridotte per risparmiare spazio?
4. **Ricerca su tutto l'archivio:** serve, per esempio "tutte le foto a 5 stelle di quest'anno"?
   Senza catalogo richiede comunque un indice locale (rigenerabile).
5. **Lingue:** vanno bene le 7 proposte?
6. **Formato del file delle modifiche:** scrivere anche stelle ed etichette in XMP standard, così
   altri programmi le vedono? Non importa da Lightroom, ma rende i file leggibili altrove.
7. **Cosa manca?** Funzioni di Lightroom che usi spesso e che qui non vedi.
