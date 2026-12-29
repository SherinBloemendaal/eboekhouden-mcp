# The form between the server and the page of a card

One page (`kaart.html`) draws every card. The server makes every word and every amount; the page adds up nothing, formats nothing and knows no
kind of booking. It draws the blocks below in the order they come, each text with `textContent`.

The answer of a card tool has the card under `_meta["eb-mcp/kaart"]`. `content` has a short text for the model and for an app that shows no
pages. `structuredContent` is small: `{"voorstel_id", "versie", "status"}` or what else names the thing.

```json
{
  "vorm": 1,
  "titel": "Voorstel 4417",
  "kop": [{"label": "Bedrijf", "waarde": "Noordduin Verhuur", "vet": false}],
  "vel": [ ...blocks ],
  "noten": [{"tekst": "...", "lezen": true}],
  "knop": {"tekst": "Boeken in de chat", "onder": "Je krijgt een vraag met alle gegevens. ...", "zin": "one fixed sentence for the chat"},
  "melding": {"tekst": "Dit voorstel wacht niet meer: ...", "fout": true},
  "kaarten": [{"kop": "Houthandel De Eik", "onder": "Betaalde factuur", "rechts": "€ 500,00", "stand": "Wacht op je akkoord", "kaart": { ...a card without "opnieuw" }}],
  "opnieuw": {"tool": "voorstel_tonen", "argumenten": {"voorstel_id": 4417}},
  "gezien": "64 of 0-9a-f"
}
```

- `kop`: facts of the server itself. What somebody else chose stands in `vel`, and in `kop` only as the value beside a label of the server.
- `noten`: small, below the sheet. `lezen` is one that has to be read: in the colour of the text and bold.
- `knop`: null when there is nothing to press. `onder` is said below it. The page puts `zin` in the chat and does nothing else.
- `melding`: said in the place of what stands under the buttons, null when there is none. `fout`: in the colour of a warning.
- `kaarten`: for several at once. Each is a row that opens and closes its own card; one is open at a time or none. `vel` is empty then.
- `opnieuw`: how the page reads the same again, with the name the app knows the tool by. `gezien` is a word over all that is shown: when it is
  another one, what stood there changed.
  A card in `kaarten` has its own `gezien`, since a press on it looks at that one alone.
- `titel` is for a screen reader. What has to be seen stands in `kop` or `vel`.
- Every field can be missing, and is then as null or empty. An unknown block is not drawn, and the page says that something could not be shown.

## Blocks of `vel`

| `soort` | Fields | How it looks |
|---|---|---|
| `boven` | `titel`, `onder`: list of lines, `rechts`: an amount | Title bold 16px, lines small and muted, the amount 20px at the right |
| `tabel` | `kolommen`: `[{"naam", "rechts": bool}]`, `rijen`: `[{"cellen": [{"tekst", "klein"}]}]`, `voet`: `[{"cellen": [{"tekst"}], "vet": bool}]` | The table of frame L0m0sYA2m5. `klein` below the text of the cell, muted. A cell can be `{"tekst": ""}` |
| `feiten` | `rijen`: `[{"label", "waarde", "was"}]`, `titel` | Label and value below each other in two columns. With `was` the old value stands before the new one, struck through and said aloud as "was" |
| `bestand` | `tekst` | The soft strip with the sheet icon of frame L0m0sYA2m5 |
| `brief` | `tekst` | The message of a mail, white paper as in frame GpHldAFP3g, line breaks kept |
| `papier` | `titel`, `van`, `feiten`: `[{"label", "waarde"}]`, `tabel`: as the block, `som`: `[{"label", "waarde", "vet"}]`, `onder`: list of lines | The invoice of frame GpHldAFP3g, white paper in every theme |
| `let_op` | `titel`, `tekst`, `rijen`: `[{"label", "waarde", "was"}]` | A warning at the place where it stands: the colour of danger at its left edge and in its title, the text in the colour of the text |
| `dagen` | `dagen`: `[{"dag", "regels": [{"naam", "onder", "bedrag", "bij": bool, "stand"}]}]` | The bank lines of frame dd57WWWdhW. `bij`: money that came in, green |
| `eerder` | `titel`, `rijen`: `[{"links", "onder", "rechts"}]` | What was booked before for this relation: small rows |
| `tekst` | `tekst`, `zacht`: bool | One line or a few |
