# Rail data packs: plan

> **A plan, not a description of the program.** Only the [export of one line](../line-data.md#export-a-line) is built. The rest waits for the
> [open choices](#open-choices). It belongs to step 3 of the [roadmap](../roadmap.md).

**Goal.** A person installs fredhub, and it gets the signal sites, directions and signal codes of the lines nearby without files made
by hand. A person who made such files can give them to others. A value that the user corrected is never replaced.

## What exists today

| Data | Where it is | Evidence and confidence today |
|---|---|---|
| Signal codes of a railroad | In the program: `crates/core/data/itc-codes/802-up.tsv` | For each code: `confirmed`, `inferred` or `unknown`, and a note |
| Directions, facing of signal 1, milepost equations | Database table `itc_lines`, from `--import-lines` | One status and one note for the whole line |
| Name, milepost, position, number of switches and signals | Database table `itc_waysides`, from `--import-waysides` | The position has a source, a confidence and an error. The two numbers have a status. Name and milepost have nothing |
| Shape of the rail, for the map and the nearest track | File `railways.json`, from OpenStreetMap at run time | None. It is a copy for one receiver, not for a pack |

What this means for packs:

- `itc_waysides` has one place for each value, and the same row has what was heard. A second import replaces the first. The hub does not
  know who gave a value, so it cannot protect a correction from a pack.
- The import accepts `~` before a milepost and then drops it. An export cannot give it back.
- An empty cell in an import deletes the value. This is right for a correction and wrong for a pack.
- An import of line data makes fredhub build its train records again. A pack that updates itself would do that at any time.
- A code table of another railroad needs a new version of the program.

## The pack

One JSON file for each line, and one for each railroad's signal codes. JSON, because each value has its own evidence. The two TSV
files stay the way to edit and import by hand. This example is made up:

```json
{
  "format": 1, "kind": "line", "revision": 3, "license": "ODbL-1.0",
  "attribution": ["© OpenStreetMap contributors"],
  "railroad": 999, "line": 1, "name": "Example Subdivision",
  "area": [40.0, -100.5, 40.4, -100.0],
  "sources": { "s1": "FRA crossing inventory + OpenStreetMap", "s2": "order of the codes behind 12 trains" },
  "rising": { "value": "north", "confidence": "confirmed", "source": "s2" },
  "falling": { "value": "south", "confidence": "confirmed", "source": "s2" },
  "first_signal": { "value": "falling", "confidence": "inferred", "source": "s2" },
  "sites": [
    { "wiu": "799900101003",
      "milepost": { "value": 100.2, "confidence": "inferred", "source": "s1", "error": 0.1 },
      "position": { "value": [40.1, -100.2], "confidence": "inferred", "source": "s1", "error_m": 60 } }
  ]
}
```

- **Format version.** `format` goes up only when an old reader would read the file incorrectly. A hub refuses a higher `format` and says that it
  needs an update. It ignores fields that it does not know. `revision` counts the changes of the data.
- **Confidence.** The three words of the code tables, with the same meaning. `confirmed`: seen at the place, by two people or on two
  days, or in a public document. `inferred`: calculated, or from the order of events. `unknown`: listed so that others can look; the
  hub does not use it.
- **A railroad's codes** (`"kind": "codes"`) have the columns of today's TSV file. A code without a row stays a number.

## How a hub selects a pack

1. The hub has the full list of packs with their `area`, and compares it with the receiver position **on the hub**. The position is
   not sent anywhere. A line is a candidate when its area, plus 40 miles, contains the receiver. The 40 miles are an assumption.
2. When the hub hears a site, its number names the railroad and the line. This is better than the distance: a pack for a line that is
   heard goes to the top.
3. The user sees the candidates and selects **Use**. The same for a new revision, with the number of values that change.

## Which value wins

For each value, not for each file:

1. **Local**: what the user imported or corrected on this hub. Always first.
2. **Pack**: `confirmed`, then `inferred`.
3. **Learned** from trains on this hub.
4. Nothing: the page says what is missing.

All data in a hub today counts as local, so an update changes nothing. A pack never writes to the local values. When two levels do not
agree, the hub uses the higher one and shows the difference in **Rail information**. When the user removes a pack, its values go and the
local ones stay.

## Contributions

1. The user downloads the line from **Signals**, **Rail information** (built), reads the files, and removes what is not for others.
2. The user sends them. fredhub never sends them by itself.
3. A script makes the pack file and checks it: numbers, positions in the area, mileposts in order, a source for each value, no text
   that looks like an email or an internal address.
4. A person reviews it. A value becomes `confirmed` only with the evidence above. Two contributors who used the same source are one source.

**A contribution can show where the person lives**, because the line passes near the receiver, and the account that sends it has a
name. The page and the guide say so. A long line, or several lines, tells less than the five sites around a house.

## What an export never has

The export of today has none of these, and has no option for them, except the note of the line:

| Not in the file | Why it can be sensitive |
|---|---|
| Position, name or label of the receiver; distance to the track | Shows a home |
| Trains, locomotives, passes, and all times, also the time of the import | Shows what was heard, and when |
| Sites that were heard but have no imported value; number of messages; signal states | Shows the range of the receiver |
| Numbers of switches and signals that fredhub detected itself | From received messages; only imported numbers go in |
| The note of a line (`evidence`), unless the user selects it | Free text: it can name a place, a person or a train |

Names, the subdivision and the source of a position are also text that the user wrote. They are in the file, because it is of no use without them.
The page tells the user to read the file first.

## Licenses of the source data

Checked on 2026-12-22. This is not legal advice.

| Source | Used for | State |
|---|---|---|
| OpenStreetMap | `wayside-positions.py` moves each crossing to the rail and measures along the shape of the rail. So **each position that it calculates comes from OpenStreetMap geometry** | **Confirmed:** ODbL 1.0; a public database derived from a substantial part must have the same license and name the source |
| | Is a pack with such positions a "derived database"? | **Not confirmed.** The guideline of the OpenStreetMap Foundation calls a one-time extract of fewer than 100 features not substantial. A collection of packs grows past that, so the plan treats it as yes |
| FRA crossing inventory | Milepost and position of road crossings | **Confirmed:** its data page says public domain |
| FRA mileposts | Position of whole mileposts | **Not confirmed:** its data page names no license, and says that the points come from several sources |
| NTAD rail network (BTS) | Subdivision names, sidings | **Confirmed:** its service text says a work of the US government, free to use |
| Timetables and track charts of a railroad | Mileposts typed by a user | **Not confirmed:** a document can have a copyright, and its use can have limits. Do not send copies of pages |
| Site numbers and codes heard on the radio | All packs | **Not confirmed:** whether a rule limits the publication of such data |
| ITCMon tables | Not used | License unknown. Do not use |

The program does not store OpenStreetMap data in `itc_waysides` by itself: it moves a site to the rail only when it draws (confirmed in the
code). An export names OpenStreetMap when the source column has `osm`, as the script writes it. If the user wrote the source in another
way, or left it empty, the export cannot know it.

## Open choices

Each has a recommendation. None is decided.

| # | Choice | Options | Recommendation |
|---|---|---|---|
| 1 | Where do packs live, and with which license? | a) In this repository, MIT. b) In a repository of their own, ODbL. c) As b, but calculate the positions from NTAD geometry, which has no such condition | **b.** It is correct with positions from OpenStreetMap, and data can change without a release. c is possible later: nobody has measured its position error |
| 2 | File format | a) JSON, one file for each line. b) The two TSV files with more columns. c) A SQLite file | **a.** Evidence for each value makes TSV wide. Git cannot show the changes of c |
| 3 | How does a pack get to a hub? | a) In the image. b) The user imports a file. c) A button downloads all packs. d) Automatic updates | **b first, then c.** One download of everything does not tell the server which line is near. d would rebuild the trains without a question |
| 4 | Where does the hub keep pack values? | a) New tables beside the old ones. b) A source column in the old tables. c) Only files, read at each start | **a.** Existing data stays as it is and becomes "local". An older version ignores the new tables, so a rollback works. The code that reads sites must change in one place: a view |
| 5 | Pack or learned value first? | a) Pack. b) Learned. c) Learned only before an `inferred` value | **a.** It gives the same result on each hub, and the difference is shown. Look again when learning has worked on a second line |
| 6 | Are `inferred` values used? | a) Yes, and marked. b) Only `confirmed` | **a.** Almost all values are inferred today. b would show nothing |
| 7 | Keep the `~` of a milepost? | a) A new column for the milepost's confidence. b) No | **a**, together with choice 4. It is a database change |
| 8 | Which line is first? | a) The confirmed line of the maintainer. b) A line of another person who agrees. c) Wait for several lines | **c, or b.** A single published line shows the area of its receiver. Only the owner of the data can decide a |

## Order of work

1. Export of one line. **Built.**
2. After choices 1 and 2: the format description, and the script that makes and checks a pack.
3. After choices 4 to 7: storage, the order of values, and import of a pack file.
4. After choices 3 and 8: the list of packs, selection by location, the download button.
5. Signal codes in packs, after the first evidence for a second railroad.
