# Line data: signal sites and lines

> **Optional and experimental, for advanced users.** You do not need this page to use fredhub. Gathering rail information for more
> lines and railroads is a work in progress: see the [roadmap](roadmap.md). The file formats can change.

ITC messages say what a signal shows, but not where the signal is. fredhub does not contain this information yet, for any line. The
one line that works uses files made as described here. Without the information, fredhub shows signal states and locomotives, but no
train positions, arrival times, compass direction, length or speed from signals. On Union Pacific lines it learns the order of the
signal sites from the trains after some days. Then it shows the trains, with a direction "towards" a signal site, and an estimated arrival
time.

**Confirmed on one Union Pacific line only.** On other railroads the codes of the signals have no known meaning, so
fredhub cannot find trains from them yet, also with line data. See [itc-railroads.md](technical/itc-railroads.md).

A [data pack](#data-packs) has the finished data of one line. The public collection is [fredhub-packs](https://github.com/jschmall/fredhub-packs). It has no packs yet.
If there is no pack of your line, you make two text files:

| File | One row for each | Tells fredhub |
|---|---|---|
| Signal sites | wayside | Name, mile marker, position |
| Lines | line | The direction of the numbers, and which way the signals face |

A **wayside** is the equipment at the track that sends the state of one group of signals and switches. A **milepost** (mile
marker) is the distance along the line, as the railroad counts it. A **subdivision** is a named part of the network.

Both files are tab-separated text (TSV) with a header row. Lines that start with `#` are skipped. Do not put these files
in a public place: they show where you live.

**Two or more lines near you:** put them all in both files. fredhub uses the nearest line, and each other line that passes your station at
most 3 miles away. The signal sites of such a line must start before your station and end after it.

**What is missing on your lines:** open **Signals** and select **Rail information**. It lists each line that fredhub hears, what is
missing, and the first lines of both files to copy.

## 1. Find your waysides

Run the ITC receiver for some days. The **Signals** page lists each wayside that fredhub hears, with its number:
`7RRRLLLGGGSS`.

| Part | Meaning |
|---|---|
| `RRR` | Railroad (802 = Union Pacific) |
| `LLL` | Line |
| `GGG` | Group: the place on the line. On the confirmed line the groups are in order along the track |
| `SS` | Device |

`http://<hub>:8080/api/itc/waysides` gives the same list as JSON.

## 2. Find the mileposts

You need the milepost of each wayside. Sources: a public track chart or timetable, or the sign on the signal, if you can read it
from a public place. Stay off railroad property. An approximate milepost is better than none: write `~` before it.

Make `waysides-in.tsv` with tabs between the columns. This example is made up:

```
wiu	name	milepost
780299910003	Signal 100	100.2
780299910203	Signal 102	~102
```

When two waysides around an unknown one have mileposts, `scripts/wayside-mileposts.py` can estimate it from the times that
trains pass. It needs at least 5 trains at a steady speed.

## 3. Calculate the positions

If you know the latitude and longitude of each wayside, write them in the file yourself and go to step 4. Else two scripts
calculate them from public data in the United States:

- road crossings and mileposts from the FRA (Federal Railroad Administration)
- the rail network from the BTS
- the shape of the track from OpenStreetMap

The scripts need Python 3 and no other package.

```sh
scripts/fetch-rail-data.py fetch --railroad UP --state 99 --subdivision example --out rail-data
scripts/wayside-positions.py --railroad UP --state 99 --subdivision example --osm-name 'Example Subdivision' \
    --fetched rail-data waysides-in.tsv -o waysides.tsv --report report.tsv
```

- `--state` is the two-digit FIPS code of the state. `--subdivision` is text in the name of the subdivision.
- `--equation BACK=AHEAD` (more than once if necessary): a milepost equation, a place where the numbers jump. For example
  `120.50=118.25`.
- `--mileposts-subdiv REGEX` keeps only the FRA mileposts of your subdivision. `--mileposts-for approx` uses them only for
  waysides with a `~`.
- The result has an estimated error for each wayside. Check some of them on a map.
- `scripts/fetch-rail-data.py sidings rail-data --waysides waysides.tsv` compares the ends of sidings with your control points. It
  finds missing or wrong ones.

`--help` and the first lines of each script have all options.

### Columns of the signal site file

| Column | Meaning |
|---|---|
| `wiu` (or `wiu_address`) | Wayside number, 12 digits. The only necessary column |
| `name`, `subdivision` | Text for the pages |
| `milepost` | Number, `~` before it is allowed |
| `lat`, `lon` | Decimal degrees |
| `position_source`, `position_confidence`, `position_error_m` | Where the position comes from, and its error in meters |
| `switches`, `signals` | Number of each, when the automatic detection is wrong. Give both, or leave both empty |
| `layout_status` | `confirmed` or `inferred` (default) for these two numbers |
| `signal_directions` | Only for signals that do not follow the rule of the line. See the next section |

An empty cell deletes the value in the hub. A column that is not in the file does not change it.

### One signal with a different direction

The file for lines has one rule for all signals of a line (`first_signal`, step 4). At some sites, one signal does not follow this rule.
An example is a site with two signals for each direction. Give this signal its own direction in the column `signal_directions` of the signal site file.

This example is made up:

```
wiu	name	signal_directions
780299910003	CP Hilltop	2=falling
780299910403	CP Example	2=falling;4=rising
```

- Write the number of the signal, `=`, and the direction. Put `;` between two signals.
- The number is the number on the **Signals** page, from 1 to 12.
- The direction is `rising` or `falling`, as in the file for lines. It is the direction of the trains that the signal is for.
- Write only the signals that do not follow the rule. The other signals of the site follow `first_signal`.
- A new cell replaces the full old value of the site. Write all exceptions of the site again.
- The value has an effect only if the line is in the file for lines.
- If a cell has an error, fredhub refuses the full file. The message shows the row and the cause.

To find such signals, open **Signals** and select **Rail information**. **Learned from the trains** shows each signal
that does not agree with your files, with the value for this column. This is an estimate. Look at the number of trains first.

### Positions from a public FCC list

PTC-220, LLC is the company of the railroads that has the radio licenses. It gave the FCC lists of its radio sites, with the position of each
site. If your sites are in these lists, `scripts/fcc-sites.py` can write their positions and estimate their mileposts. The lists have many
sites of Union Pacific, BNSF and Norfolk Southern. They have almost no signal sites of CSX.

1. Open the [license search of the FCC](https://wireless2.fcc.gov/UlsApp/ApplicationSearch/searchAppl.jsp) in your browser. Scripts cannot download from it.
2. Search for the file number of your region. The regions have large areas in common, so more than one can apply:

   | AMTS region | File number | States with sites |
   |---|---|---|
   | 1 | 0010856225 | NJ, NY, PA |
   | 2 and 5 | 0008962575, 0008962604 | Region 2: DE, DC, MD, NC, PA, SC, VA, WV. Region 5: IL, IN, MI, MN, NY, OH, PA, WI |
   | 3 | 0010226683 | FL, GA, SC, parts of AL and NC |
   | 4 | 0008962578 | AL, AR, IL, IA, IN, KS, KY, LA, MN, MS, MO, NE, ND, OH, OK, PA, SD, TN, TX, VA, WV, WI |
   | 6 | 0008962547 | AZ, CA, OR |
   | 10 | 0009583919 | AZ, CA, CO, ID, MN, MT, ND, NE, NM, NV, OK, OR, SD, TX, UT, WY |

3. Download the newest attachment with the name "Schedule D PTC Site Data".
4. Install `pdftotext` (on Debian and Ubuntu: `apt install poppler-utils`).
5. Download the mileposts, with the area of your line (south, west, north, east):

   ```sh
   scripts/fetch-rail-data.py fetch --railroad UP --bbox 41.0,-100.5,41.3,-99.5 --only mileposts --out rail-data
   ```

6. Read the list, then make the file of the signal sites. Write your own line after `--line`:

   ```sh
   scripts/fcc-sites.py read region.pdf -o sites.tsv
   scripts/fcc-sites.py draft --sites sites.tsv --hub http://<hub>:8080 --line 802:999 \
       --railroad UP --mileposts rail-data/mileposts.csv -o waysides.tsv
   ```

7. Read the report. It tells which sites are not in the list, and why a site has no milepost.
8. Compare the mileposts with the times of trains: `scripts/wayside-mileposts.py`.

The file has only sites that fredhub received and that have no position yet. Thus the import does not change a position that you have.

> **The result is a draft.** The list shows planned radio sites. In a check on one line, approximately 1 in 10 positions was 0.6 to 1.5 miles wrong.
> Thus each position has the confidence `inferred` and an error of 1,600 m.

Do not publish the list or a copy of it. The company wrote it, not the US government. For a data pack, read the
[permitted sources](https://github.com/jschmall/fredhub-packs/blob/main/CONTRIBUTING.md#permitted-sources).

## 4. Describe the line

Make `lines.tsv` (made-up example):

```
railroad	line	rising	falling	first_signal	equations	status
802	999	north	south	falling	120.50=118.25	inferred
```

| Column | Meaning |
|---|---|
| `railroad`, `line` | The `RRR` and `LLL` parts of the wayside number |
| `rising`, `falling` | Direction names. `rising`: where a train goes when the group numbers get higher |
| `first_signal` | `rising` or `falling`: the direction of the trains that signal 1 is for. The other signals are for the other direction. For exceptions, use [`signal_directions`](#one-signal-with-a-different-direction) |
| `equations` | Optional: `back=ahead`, with `;` between them |
| `status` | Optional: `confirmed` or `inferred` (default) |
| `evidence` | Optional: a note |

fredhub can estimate `first_signal`: open **Signals**, select **Rail information**, and look at **Learned from the trains**. If the
estimate is good enough, the first lines of the file have it. To find it yourself, look at one train whose direction you know. The signal that changes to 14 or 15 (restricting or stop) when the
front of the train passes is a signal for that direction.

## Import

```sh
docker compose cp waysides.tsv fredhub:/tmp/
docker compose cp lines.tsv fredhub:/tmp/
docker compose exec fredhub fredhub --import-waysides /tmp/waysides.tsv
docker compose exec fredhub fredhub --import-lines /tmp/lines.tsv
docker compose restart fredhub
```

After the restart, fredhub builds all trains again from the stored data. It does this after an import of lines, and after a change of
`signal_directions`. You can import a corrected file at any time.

Without a restart, over HTTP, when `FREDHUB_INGEST_TOKEN` is set:

```sh
curl -H "Authorization: Bearer $TOKEN" --data-binary @waysides.tsv http://<hub>:8080/api/itc/waysides/import
curl -H "Authorization: Bearer $TOKEN" --data-binary @lines.tsv http://<hub>:8080/api/itc/lines/import
```

**Check:** Live shows the track diagram, with your station as a dashed line. This needs `FREDHUB_LAT` and `FREDHUB_LON`, and
the ITC receiver must be on. The map also needs the EOT and HOT receivers. `http://<hub>:8080/api/itc/line` shows the line, or the `reason` that there is none.

## Export a line

Open **Signals**, **Rail information**, **Export a line**. It downloads what you imported for one line, as the same two files. Use them to
keep a copy, to edit it, or to give it to someone. The other hub reads them with the import above.

- Not in the files: your position, the name of your station, trains, times, and signal sites that you heard but did not import.
- The `evidence` note of the line is only in the file **Directions with your note**. If you import a file without the note, fredhub
  deletes the note of that line.
- An approximate milepost keeps its `~`, if you imported it with a version after 0.33.0. Older versions did not store it: import the file again.
- The values of an installed [data pack](#data-packs) are not in the files.
- A column that is empty for all sites is not in the file. An empty cell in another column deletes that value in the hub that imports the file.

**Before you give the files to someone:** read them. They have the names and sources that you wrote, and they show a line near you. If
the positions come from `wayside-positions.py`, they are made with OpenStreetMap data. Then keep the line about OpenStreetMap at the top:
its license (ODbL) asks for it. See [data-packs.md](technical/data-packs.md#licenses-of-the-source-data).

Over HTTP, without a token:

```sh
curl -OJ 'http://<hub>:8080/api/itc/waysides/export?line=802:999'
curl -OJ 'http://<hub>:8080/api/itc/lines/export?line=802:999'          # &notes=1 adds the note
```

## Data packs

A data pack is one JSON file with the mile markers, positions and directions of one line, made by another person. The public
collection is [fredhub-packs](https://github.com/jschmall/fredhub-packs), with the ODbL 1.0 license. It has no packs yet. The file format is in [data-packs.md](technical/data-packs.md#the-pack).

**Import:** open **Signals**, **Rail information**, **Data packs**. Select the file, type the import token (`FREDHUB_INGEST_TOKEN`) and select
**Check the file**. The page shows what changes. Then select **Install**. Without the token, use the command:

```sh
docker compose cp pack.json fredhub:/tmp/
docker compose exec fredhub fredhub --import-pack /tmp/pack.json
docker compose restart fredhub
```

- **Your own values always come first**, for each value: a name, a milepost, a position, the number of switches and signals. The directions
  of a line are one value. The `signal_directions` of a site are also one value. A pack never changes what you imported. The page lists where the two are different.
- What fredhub learns from the trains comes after the pack.
- Approximate mileposts have a `~` on the Signals page. A value that the pack marks as `unknown` is not used.
- fredhub builds the trains again after a change, from the signal data that it still has.
- **A new revision** replaces the installed one. fredhub refuses an older revision: remove the pack first.
- **Remove:** on the same page, or `fredhub --remove-pack 999:1` (railroad and line). Your own values stay.
- fredhub checks the file first. If one value is not correct, it imports nothing and tells you where the error is.

fredhub cannot check that a position or a direction is true. Use a pack only from a person that you trust.

Over HTTP, with the token:

```sh
curl -H "Authorization: Bearer $TOKEN" --data-binary @pack.json 'http://<hub>:8080/api/itc/packs/import?check=1'   # only a check
curl -H "Authorization: Bearer $TOKEN" --data-binary @pack.json http://<hub>:8080/api/itc/packs/import
curl -H "Authorization: Bearer $TOKEN" -X POST 'http://<hub>:8080/api/itc/packs/remove?line=999:1'
```

### Make a data pack

`scripts/data-pack.py` makes a pack from the two files of [Export a line](#export-a-line). It needs only Python 3, and it sends nothing.

**A pack can show where you live.** The line passes near your receiver, and each signal site has a position. A long line tells less than the
five sites around a house. Read the pack before you give it to someone. If you are not sure, do not give it.

1. Export the line. Remove the rows that are not for others from the file of the signal sites.
2. Select a license for the pack. The script has no default. A pack for fredhub-packs always has `ODbL-1.0`. If the positions come from OpenStreetMap, its license (ODbL 1.0) can apply to the pack.
   See [Licenses of the source data](technical/data-packs.md#licenses-of-the-source-data).
3. Make the pack. This example is made up:

   ```sh
   scripts/data-pack.py make --waysides waysides.tsv --lines lines.tsv --license 'ODbL-1.0' \
       --source milepost='FRA crossing inventory' --source line='Order of the codes behind 12 trains' \
       --source 'Signs at the track' -o pack.json
   ```

4. Read the errors and the warnings. If there is an error, the script writes no file. Correct the TSV file and make the pack again.
5. Open `pack.json` and read all names and sources.

| Option | Meaning |
|---|---|
| `--source TEXT` | Where the values come from. Write `KIND=` before the text for one kind: `name`, `milepost`, `position`, `layout`, `signal_directions` or `line`. A position keeps the text of its column `position_source` |
| `--confirmed name,milepost` | You state that these values are confirmed. See the [meaning of the word](technical/data-packs.md#the-pack). A milepost with `~` is never confirmed. Without this option, they are `inferred` |
| `--revision N` | 1 for the first pack. Add 1 for each change |
| `--name`, `--line`, `--area` | Only necessary if the script asks for them |
| `--any-order` | Mileposts out of order give a warning, not an error. `make` writes this in the pack, and fredhub then accepts it. Use this only if the group numbers of the line are not in the order of the track |

The note of the line (`evidence`) and signal sites without a value do not go into the pack.

**Do a check of a pack** that you received or changed: `scripts/data-pack.py check pack.json`. The check cannot tell if a position is true.
It finds only typical private text, so it does not replace step 5.

**Give a pack to others:** read the [guide of fredhub-packs](https://github.com/jschmall/fredhub-packs/blob/main/CONTRIBUTING.md) first. It has the permitted sources and tells how to send the pack.

## Locomotive numbers

fredhub learns the number of a locomotive when it hears a message that has it. No import is necessary. If you already have a list,
import it with `--import-locos FILE`, or `POST /api/itc/locos/import`. The TSV has the columns `radio` (radio ID, six hex digits) and
`address` (`l.<railroad>.<railroad>+<number>`), and optionally `packets`, `first_utc` and `last_utc`.
