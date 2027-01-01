# Kroma: roadmap

Stato al 1 gennaio 2027, versione 0.4.1.0. Le feature e le loro versioni vengono da `docs/FEATURES.md` e dal
catalogo condiviso ("Kroma – catalogo feature"); qui sono messe in ordine di lavoro, con lo
stato vero del codice. Una voce è **fatta** solo se funziona nell'app ed è stata provata.

## Dove siamo: 0.1

Il codice della 0.1 è tutto scritto: Kroma apre le foto, le sviluppa, salva le modifiche,
ritaglia, esporta e ha i pacchetti di installazione. Quello che manca è la prova sul campo:
qui sotto, per ogni voce, cosa è provato e dove, e cosa no. Le prove senza nota sono fatte su
Linux (finestra virtuale, sviluppo sulla CPU) e sui file di esempio CR2 (200D), RAF (X-T3),
ARW (A7 III) e NEF (D750).

Provato da te su Linux (23 dicembre): la foto sviluppata sulla GPU vera, l'HDR nell'app e la
fluidità dell'esposizione in 4K HDR a schermo intero.

Da provare su hardware vero, prima di chiamarla 0.1:
- i gruppi sul telefono ad altezza normale, senza tirare su il pannello (provati in una finestra stretta col mouse, non con le dita);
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
4. ✅ **Modifiche salvate:** file `.kroma` accanto alla foto, scritto a ogni modifica; annulla e ripristina con cronologia (Ctrl+Z, Ctrl+Shift+Z). La cronologia è una lista visibile e resta nel file.
5. ✅ **Regolazioni globali:** luce (esposizione, contrasto, luci, ombre, bianchi, neri), bilanciamento del bianco in Kelvin per i RAW, presenza (texture, chiarezza, foschia, vividezza, saturazione, bianco e nero), curva parametrica e a punti, colore per tinta (HSL, 8 tinte), dettaglio (nitidezza, riduzione rumore), ottica (profilo obiettivo, aberrazione cromatica, distorsione, vignettatura); istogramma dal vivo e avviso di luci e ombre tagliate (tasto J).
6. ✅ **Ritaglio:** proporzioni (libera, originale, 1:1, 4:5, 3:2, 16:9…), scambio verticale/orizzontale, guide, raddrizzamento manuale e automatico, rotazione di 90°, rifletti.
7. ✅ **Esportazione SDR:** JPEG, PNG, TIFF a 16 bit; sRGB, Display P3, Adobe RGB con profilo ICC; lato lungo; metadati; esportazione in blocco con coda, avanzamento e preset salvati.
8. ✅ **Flusso di lavoro:** stelle, bandierine, etichette colore, filtri; copia e incolla delle impostazioni; preset di sviluppo (quelli del motore e i tuoi); confronto prima/dopo (tasto `\`). I preset sono in gruppi, con i nomi tradotti e l'anteprima sulla foto passandoci sopra; i tuoi si possono eliminare.
9. **Comandi:** ✅ scorciatoie da tastiera; ✅ vibrazione sugli scatti delle barre; pizzico per lo zoom scritto ma provato solo sull'emulatore.
10. **HDR nell'app**
    - ✅ Desktop: finestra propria con superficie PQ o scRGB; la foto (sviluppata in virgola mobile quando ha l'HDR acceso, interruttore HDR nella sezione Luce) sta sotto l'interfaccia, che resta al bianco SDR. Gli interruttori si vedono solo dove lo schermo ha l'HDR (provato dicendolo a Kroma, mai su schermi veri di Windows e Android). Si accende in Impostazioni > HDR display e vale dal riavvio. Provato sul tuo schermo HDR su Linux; Windows da provare.
    - ✅ Android: la stessa finestra, con l'interfaccia disegnata da Skia; margini di barre, notch e tastiera letti dal sistema. Provata sull'emulatore Android 15 in PQ (libreria, apertura del CR2, alone, mezzaluna, ritorno dall'app in pausa); da provare sul tuo telefono.
11. **Rilascio**
    - ✅ Workflow **Release** a ogni versione nuova, che la pubblica da solo: installer Windows x64 e ARM64, AppImage Linux x86_64 e aarch64, APK firmato, checksum. Vedi `docs/RILASCIO.md`.
    - ✅ APK firmato con una chiave stabile, pubblica nel repository: il rilascio non ha bisogno di segreti
    - ✅ Registro degli errori con i crash: `registro.txt` nella cartella delle impostazioni.

## Tutto il catalogo, riga per riga

Ogni voce del catalogo condiviso, con lo stato vero del codice al 25 dicembre 2026.

- ✅ c'è nell'app ed è provata qui su Linux
- 🔶 scritta, ma con una parte non provata o non fatta (è detto quale)
- ⬜ manca

### File
- ✅ Apri cartelle, sottocartelle comprese
- 🔶 Sposta, copia, cestino con annulla (sposta e copia in un'altra cartella: test del motore passati, nell'app da provare)
- ✅ RAW e JPEG della stessa foto come una foto sola
- ✅ Importa da una cartella, con cartelle per data, copia di sicurezza e verifica byte per byte · 🔶 riconoscimento della scheda appena inserita (mai provato con una scheda vera, né su Android)
- ✅ Rinomina in blocco con modello del nome (F2)
- ✅ Cartelle sorvegliate: le foto nuove entrano da sole nella griglia · 🔶 copie identiche, dentro la scelta assistita (test passati)

### Navigazione e scelta
- ✅ Griglia, zoom ai pixel veri, prima/dopo, stelle, bandierine, etichette, filtri, ricerca
- 🔶 Striscia delle foto sotto lo sviluppo, ordinamento, passaggio automatico alla foto dopo (da provare nell'app)
- ✅ Confronto affiancato · ✅ raccolte · ✅ pile, anche da sole dalle raffiche (l'impilamento automatico è provato solo dai test)
- 🔶 Scelta assistita: serie, occhi chiusi, foto mosse (tarata su quattro RAW veri e su foto mosse e occhi chiusi ad arte; nell'app visto solo l'avvio)
- ✅ Griglia che disegna solo ciò che si vede (provata con 3000 foto)

### Metadati
- ✅ Scheda della foto, parole chiave, XMP nei due sensi con Lightroom
- 🔶 Titolo e didascalia · autore e diritti all'esportazione (da provare nell'app)
- ✅ Suggerimenti di parole chiave, dalle foto vicine nel tempo e nella cartella · ✅ mappa senza internet (coste, strade e 7300 città nelle otto lingue), foto messe a mano o con una traccia GPS, ricerca per città · ✅ luogo scritto nel file `.xmp` e letto da lì · ✅ correzione di data e ora · ✅ volti: la libreria riunisce le foto della stessa persona e le dai un nome (tutto sul dispositivo; il riconoscimento, 39 MB, si scarica quando lo chiedi; provato su poche foto)

### Colore
- ✅ 22 profili, avviso di luci e ombre tagliate, istogramma, vettorscopio (sul telefono no: non c'è ancora posto)
- 🔶 Import di profili `.dcp` e LUT `.cube` (test passati, finestra di importazione da provare)
- ✅ Profilo del monitor: quello del sistema o un file · 🔶 su Windows e con due monitor (mai provato) · ✅ prova colore su sRGB, Display P3 e Adobe RGB, con avviso dei colori che non ci stanno · 🔶 su carta, col profilo della stampante (mai provata con un profilo vero)

### Regolazioni, curve e colore
- ✅ Tutte quelle di base, curva parametrica e a punti, HSL, color grading, mix del bianco e nero, calibrazione, bianco automatico
- 🔶 Luce automatica · 🔶 colore puntuale (fino a 8 colori presi dalla foto)

### Dettaglio
- ✅ Nitidezza, riduzione rumore classica
- 🔶 Frange viola e verdi su tutta la foto
- 🔶 **Riduzione rumore sul RAW** (BM3D sui dati del sensore, sulla GPU; solo sensori Bayer) · 🔶 riduzione rumore con una rete per tutto il resto: JPEG, TIFF, Fujifilm X-Trans (SCUNet, 72 MB da scaricare una volta; la parte guardata arriva subito, il resto segue. Provata su un JPEG di 1,7 MP e su un RAW Fujifilm intero di 26 MP: 22 secondi per la parte guardata e 16 minuti per tutta, su un computer senza scheda grafica; mai su una scheda vera) · 🔶 riduzione rumore con una rete, a scelta (DRUNet, 131 MB da scaricare una volta: nei test lascia un terzo di rumore in meno del filtro; lenta: su un RAW Canon di 24 MP, senza scheda grafica, quasi tre minuti per la sola parte guardata; mai provata su una scheda grafica vera né su una foto RAW intera) · 🔶 super risoluzione 2× all'esportazione (DPSR; provata su una foto piccola, mai su una scheda grafica vera; non scrive in HDR) · 🔶 dettagli RAW migliorati («Dettaglio massimo»: la stessa rete ricostruisce i colori mancanti; in quattro ritagli di prova smontati e rimontati, da pari a 7 dB meglio del metodo migliore fra quelli classici; su un RAW vero toglie quadratini e colori falsi, non aggiunge nitidezza. Molto lenta: mai fatta su una foto intera né su una scheda grafica vera) · ✅ moiré su tutta la foto

### Geometria
- ✅ Ritaglio, profili obiettivo, distorsione e vignettatura a mano
- 🔶 Prospettiva: raddrizzamento dalle linee della foto e a mano · ✅ linee guida disegnate sulla foto

### Ritocco
- ✅ Macchie e polvere, con ricerca automatica
- 🔶 **Rimozione di oggetti con l'AI**: un tocco toglie la cosa intera, una passata quello che copre, quattro versioni · ✅ polvere sul sensore, 🔶 passanti tolti con un tocco (rilevatore NanoDet: provato su nove foto, chi è il soggetto resta; se sono tutti piccoli e sparsi se ne vanno tutti; folle fitte mai provate) · 🔶 la cosa tolta si porta via la sua ombra (trovata per calcolo, si può spegnere; provata su sei foto: non prende quelle che toccano un'altra cosa scura). Dietro le cose grandi davanti a un muro o a un marciapiede quello che la rete inventa si vede ancora · ⬜ riflessi · ✅ occhi rossi · 🔶 occhi degli animali (non provati)

### Maschere
- ✅ Pennello, lineare, radiale, luminanza, colore, combinazioni
- ✅ **Intelligenti, sul dispositivo:** soggetto, cielo, sfondo, oggetti al tocco, persone e loro parti (viso, pelle, capelli, vestiti, occhi, labbra, denti, sopracciglia)
- 🔶 Ricalcolate su ogni foto quando si copiano
- ✅ Per profondità: vicino, lontano, o da una distanza a un'altra toccando la foto · ✅ contornando l'oggetto

### HDR e unioni
- ✅ Sviluppo HDR · 🔶 esportazione HDR (JPEG con gain map, AVIF, JPEG XL, PNG: file creati e controllati dai test, non guardati su uno schermo HDR)
- 🔶 Regolazione della resa SDR di una foto HDR (scritta, da provare)
- ✅ Unione HDR · ✅ panorama · 🔶 panorama HDR (solo nei test del motore) · ✅ fuoco composto · ✅ via i passanti (mediana) · 🔶 meno rumore (media) · 🔶 scie di luce

### Effetti
- ✅ Vignettatura, grana · ✅ sfocatura per profondità (rete Depth Anything V2: messa a fuoco col tocco, forma delle luci; veloce solo con la GPU, mai provata su una scheda vera) · ✅ bagliore · ✅ stelle sulle luci

### Flusso di lavoro
- ✅ Annulla, cronologia salvata con la foto, copia e incolla, preset (anche di Lightroom), salvataggio continuo
- 🔶 Modifica di più foto insieme (test passati; nell'app provata la selezione, non ogni azione)
- 🔶 Istantanee (da provare nell'app) · ✅ copie virtuali · ✅ preset che si adattano alla foto (sei pronti, e i tuoi: cielo, soggetto e viso si ritrovano su ogni foto)

### Esportazione
- ✅ JPEG, PNG, TIFF 16 bit, ridimensionamento, coda, preset
- 🔶 AVIF, JPEG XL, WebP, PSD, DNG; solo il soggetto su sfondo trasparente (PNG, TIFF, WebP); nitidezza di uscita, peso massimo, filigrana, nome dal modello, scelta di metadati e luogo (motore provato, finestra da provare). Il DNG porta il RAW con titolo, stelle e parole chiave, non le regolazioni
- ⬜ HEIF · 🔶 condividi da Android (scritto, mai provato su un telefono) · ✅ stampa e provini in PDF (i nomi dei file in cinese, hindi e bengalese non si scrivono ancora sul foglio) · ✅ presentazione

### Più dispositivi (0.3)
Provato con due Kroma aperti insieme sulla stessa macchina, uno con l'interfaccia da computer e uno
con quella da telefono. **Mai provato fra due dispositivi veri, su un Wi-Fi vero.**
- 🔶 Associazione con QR (codice disegnato e riletto dai test; la fotocamera provata sull'emulatore Android, mai su un telefono vero) · ✅ associazione confrontando sei cifre, senza fotocamera · ✅ ricerca automatica in rete · ✅ connessione cifrata
- ✅ Sync delle cartelle scelte, originali o RAW ridotti: modifiche, foto nuove e copie virtuali nei due sensi, anche fatte a computer spento; alla fine le modifiche tornano al computer e le copie si cancellano
- ✅ RAW ridotti (2560 px, stessi colori) · ✅ esportazione dagli originali, fatta dal computer
- ✅ Modifica da remoto: la foto arriva quando la apri, l'anteprima la sviluppa il computer. Ricerca e mappa vedono solo le foto già aperte; ⬜ le persone saltano queste cartelle
- ✅ Dal telefono, con la foto sul computer, le reti neurali e le unioni le fa il computer (0.4.1). Provate una a una con due Kroma, guardando nel registro chi lavorava (le ultime con il secondo senza la libreria delle reti): rumore AI su un JPEG, sfocatura per distanza, maschere (soggetto, sfondo, cielo, persone, oggetto al tocco, vicino, lontano), Migliora (cielo, soggetto), gomma e passanti, ritaglio suggerito, luce per profondità, cielo sostituito, impostazioni con maschere incollate, panorama, selezione assistita, esportazione (anche 2× e solo il soggetto), fermare e riprendere. Maschere e rumore provati anche sui RAW ridotti. 🔶 Iniziate e mai finite, qui senza scheda grafica: la rete del rumore e il dettaglio massimo su un RAW intero
- ✅ Conflitti: quello che è cambiato in punti diversi si unisce da solo; dove è cambiata la stessa cosa scegli tu, valore per valore, vedendo la foto, o tieni entrambe
- 🔶 **Su alcuni telefoni Android le funzioni con le reti neurali facevano chiudere l'app** (causa mai trovata, mai riprodotta qui). Dalla 0.3.1 le fa girare un altro motore: da confermare sul telefono se è guarito; al riavvio Kroma mostra il motivo e lo fa condividere
- Il sync va avanti solo mentre Kroma è aperto su tutti e due i dispositivi

### Interfaccia
- ✅ Tema scuro, disposizione adattiva, gesti, scorciatoie, schermo intero, 8 lingue
- ✅ Tema chiaro, scuro o come il sistema · ✅ menu che sfocano quello che c'è dietro, o opachi a scelta · ✅ scorciatoie personalizzabili · ✅ gruppi del pannello in ordine a piacere, o nascosti · ✅ seconda finestra con la sola foto (F11) · 🔶 a schermo intero sul secondo monitor (mai provato con due) · ✅ primo avvio guidato · 🔶 avviso quando esce una versione nuova, con la pagina per scaricarla (non si installa da solo)

### Prestazioni
- ✅ Regolazioni sulla GPU, fluide in 4K HDR · ✅ foto vicine lette in anticipo: un RAW accanto si apre subito (0.4.1) · 🔶 funzionamento senza GPU (provato solo nell'ambiente di sviluppo)
- 🔶 **Reti neurali accelerate**, scelte da sole o in Impostazioni > Reti neurali, e usate solo se danno la stessa risposta del processore, prima (la rete del rumore per JPEG e Fujifilm non usa le NPU: prepararla chiede oltre 6 GB di memoria):
  - NPU dei telefoni: Qualcomm con le sue librerie (84 MB, a richiesta), le altre attraverso Android. Provata sul simulatore di Qualcomm, mai su un telefono
  - NVIDIA RTX 30 e successive: CUDA e Tensor Core con TensorRT for RTX (90-152 MB, a richiesta). Mai provata: qui non c'è una scheda NVIDIA. RTX 20 e GTX usano Direct3D 12 o Vulkan
  - Tutte le altre schede: Direct3D 12 su Windows, Vulkan su Linux. Provata su una scheda finta (Vulkan via software), mai su una vera
  - 🔶 NPU dei portatili Snapdragon X con Windows: con le librerie di Qualcomm (62 MB, a richiesta). Provata sul simulatore di Qualcomm, mai su un portatile vero
  - ⬜ NPU di Intel e AMD

### Idee tue
- ✅ Migliora, con un cursore ciascuno: cielo, soggetto, sfondo, pelle, occhi, labbra, denti, capelli · ✅ sostituisci cielo: sei cieli pronti o i tuoi, con la luce della scena che si adatta · ✅ nebbia che cresce con la distanza · ⬜ sfocatura di tratto (significato da chiarire)
- ✅ Stile da una foto di riferimento, come curve e saturazione modificabili · ✅ impara il mio stile, dalle foto già sviluppate (provato su foto di prova; servono le tue) · ✅ assistente di ritaglio, intorno al soggetto o al viso
- ✅ Nitidezza senza aloni · ✅ gamma dinamica in 3 zone · ⬜ laboratorio degli esperimenti

### Ispirate a Luminar
- 🔶 Rilluminazione per profondità (luce vicina e lontana) · ✅ ritocco di viso e pelle (in Migliora) · ✅ raggi di sole · 🔶 ora d'oro · ✅ armonia dei colori (cinque schemi, o quello più vicino alla foto) · ✅ livelli e fusione (sei pronti o le tue immagini, sei modi, posizione e rotazione sulla foto; stanno sempre davanti a tutto)
- ✅ Sfocatura per profondità (vedi Effetti)

### Dopo la 1.0
Scatto collegato, video, consumo della batteria, controllo da un assistente AI, riga di comando,
plugin, accessibilità completa, penna con pressione, accesso fuori casa.
