# The pages

The pages use plain words. The technical names (EOT, HOT, DPU, ITC) are in text boxes, in "Technical details" and on the
technical pages. The page **What do these words mean?** explains each word; the [glossary](glossary.html) has the same words and
more technical terms.

| Page | What it shows | Needs |
|---|---|---|
| **Live** | The trains near you now, and the trains that passed today | Any receiver; the map and the track diagram need more, see below |
| **Trains** | One row for each train: time, direction, locomotives, speed, length. Filters, search and a CSV file. "Show technical columns" adds the rear device, brake air pressure, front device and remote locomotives | Any receiver |
| **Train details** | One train: a chart of its movement, and the evidence for each value | Any receiver; the chart needs ITC and rail information for the line |
| **Playback** | The trains of one rail line in the last 24 hours again, with play, pause, speed and a time bar. See [Playback](#playback) | ITC; the map needs rail information for the line, and the position of the receiver |
| **Equipment** | Locomotives and rear devices, each with its trains | ITC for locomotives, EOT for rear devices |
| **Signals** | Each signal and switch now, its history, and the trains that passed it | ITC |
| **Train-control radio** | Radio towers, channels and message rates of the 220 MHz network | ITC |
| **Receivers** | Each fredd: on or off, processing speed, lost data, processor use, radio settings; and which data the other pages show now | |
| **Setup** | Saves the position, name, time zone, map choice and speed units, with a [code from the log](configuration.md#the-page-setup). Shows which receivers send reports, and if they have decoded a message. Has the lines for the file `.env` to copy, one set for each receiver | |
| **What can I hear?** | For a position: the railroads near it, and what each receiver can probably hear, also when the answer is "nothing" | Internet access in your browser |
| **Message log** | Each stored message, newest first, with filters. It can add new messages as they arrive (at most 10 rows a second) | Any receiver |

On a phone, the menu is a bar with Live, Trains, Equipment, Signals and More.

The trains, lines, places and the map in these pictures are made up.

![Live page on a phone (demo data)](screenshots/live-phone.png)

![Trains page (demo data)](screenshots/trains.png)

![Train details page (demo data)](screenshots/train.png)

## What can I hear?

Write a position, or a ZIP code or street address of the United States, and select **Check this place**. Or select **Use my location**. You do not need a receiver, so you
can use the page before you buy one. It does not store the position.

- **Use my location** shows only when the address of your fredhub starts with `https`. Browsers do not give a location to other pages.
- For a ZIP code, the page uses the middle of its area. Thus the distances can be some miles different from those at your place.
- Write an address with the number, the street, the city and the state. Your fredhub sends it to the U.S. Census Bureau, and does not store it.

- The rail lines are the main lines of the North American Rail Network (U.S. Department of Transportation), up to 25 miles away.
- "Likely" and "possible" come from the distance only: 3 and 10 miles for the radios on a train, 15 and 25 miles for the
  train-control radio. These are rules of thumb, not measurements. Your antenna, hills and the number of trains are not in them.
- "Train-control radio" tells if the railroad uses ITC. [Railroads](railroads.md) has the list, its sources, and what fredhub can read of each railroad.
  A railroad that is not in the list shows as "Unknown".
- In Canada, only BNSF uses this radio, as [BNSF wrote in December 2025](https://bnsfbc.com/news/2025/12/09/327845-2/). For lines in Mexico, we have no source.

## App on a phone

You can add fredhub to the Home Screen. It then opens in full screen, without the bars of the browser.

**iPhone and iPad:**

1. Open fredhub in Safari.
2. Select **Share**, then **Add to Home Screen**.
3. If you see **Open as Web App**, set it to on.
4. Select **Add**.

**Android:** open fredhub in Chrome, open the menu, and select **Add to Home screen**. Chrome installs an app only when the address starts with `https`.

- The app needs a connection to your fredhub. It has no offline mode.
- On an iPhone, the app does not share its settings with Safari. Select your theme and railroad colors again in the app.
- After an update of fredhub, the app loads the new pages by itself. If it still shows the old version, close the app and open it again.

## When a page leaves something out

- A receiver counts as on while its last report is less than 5 minutes old. Values that need a receiver that is off are
  hidden. Old trains keep what was recorded.
- **The map on Live** shows only while the EOT, HOT *and* ITC receivers are all on, and it needs your position. Otherwise Live shows
  a table. The track diagram needs only ITC, your position and rail information for your line.
- **Trains that fredhub does not hear:** a train leaves Live when no signal, rear device, remote locomotive or locomotive radio reports it for 10 minutes.
  Commands from the front device to the rear device (HOT) do not count. The train comes back when fredhub hears it again.
- **Parked trains:** Live shows a train as "Parked" when its rear device reports no motion for 30 minutes. A button in "Trains now" hides
  these trains. A hidden train comes back when it moves, and it stays until fredhub does not hear its rear device for 10 minutes. fredhub knows this only from the rear device, not from signals. A rear device that is not
  on a train can also show as parked.
- **Rail crossings:** the button below the map of Live shows the open public crossings at road level, from the inventory of the Federal Railroad
  Administration. A crossing can be missing (about 1 of 6 has no position in the inventory) or can have a wrong position or street name.
- **Mile markers:** the button below the map of Live shows the mileposts of the Federal Railroad Administration. The positions are approximate, and
  some mileposts are missing. The file does not tell which railroad a milepost belongs to. When you zoom out, the map shows fewer of them:
  the multiples of 10 stay the longest.
- **Street of a train:** Trains now names the street of the nearest crossing, at most 0.3 miles away. fredhub knows the place of a train well only near a
  signal. For a train between two signals, it gives the street and the time of the last signal. The inventory can have an old street name.
- **More than one line:** Live and Trains show when a train passes you on the nearest line, and on each other line that passes you at most
  3 miles away. Live has a track diagram for each. fredhub needs the rail information of each line. A train on a line farther away has no arrival time.
- **Rail information** (where each signal is) exists for one line today. For other lines and railroads it is a work in progress:
  see the [roadmap](roadmap.md). Until then, expect no positions or track diagram in your area.
  On a Union Pacific line, fredhub learns the order of the signals from the trains after some days. Then Live shows an estimated arrival time.
- A new fredhub without a receiver shows the first steps on Live. A receiver that you did not set up is not an error.
- An empty page or list gives the reason, for example a receiver that sends no report.
- "No data" has a reason: select it. "Likely" and "possible" mean that fredhub is not sure of a match. "±" is the usual size
  of the error.

## Where the values come from

| Value | Source | Confidence |
|---|---|---|
| EOT device number, brake air pressure, motion, battery | Decoded from the message | Confirmed |
| Direction, front passed, speed, length | Times of signal changes along the line (ITC) | Estimated, with the error. The names of the signal codes are inferred |
| Locomotive numbers | ITC message with the number of the locomotive; then a match to a train by time | Number: confirmed. Match: likely or possible |
| Speed from the rear device | Doppler shift (EOT) | Estimated |

## Speed from the Doppler shift

The frequency of the EOT signal is a little high while the train comes nearer, and a little low when it moves away. The change is
about 1.4 Hz for each mph. fredhub calculates the speed from this step and the distance to the track. It needs an SDR input,
and your position or `FREDHUB_TRACK_DISTANCE_M`. With two main lines near you, fredhub must know which one the train used: from the
signals, or because both distances give about the same speed. Otherwise there is no speed.

**This speed is not shown now.** A repeater on the ground can send the EOT messages again, and it does not move. Up to 0.26.0,
fredhub measured mostly these copies, so the speeds were wrong. fredhub now measures only the messages that come directly from
the train. It shows the speed again when it agrees with the speed from the signals on sufficient trains.

fredhub measures a speed only when the result is clear. There is no speed for a slow train (below about 5 mph), a train that
stops, or a train that fredhub did not hear at the nearest point.

fredhub also holds back a device when it heard only one message from it and that message needed error correction. Most
such messages are noise. A second message confirms the device.

## Playback

This page shows again what fredhub stored in the last 24 hours, for one rail line at a time. If fredhub stored less, the time bar starts at the first data.

The place of a train comes from the signal sites that it passed:

- **Measured**: the front of the train passed a signal site at this time.
- **Estimated**: the train was between two signal sites. fredhub assumes a constant speed. It does not know if the train stopped there.
- **No place**: fredhub heard the train, but no signal site shows its place at this time. The train is in the list, not on the map.

The page shows no place before the first signal site of a train or after the last one. The rear of the train shows only while signal changes give it.

The colored parts of the time bar are the times when a train had a place. In the gray parts, fredhub received no train-control radio. The signals then show no state.

To move through the time with the keyboard, select the time bar. The arrow keys move it one minute, and Page Up and Page Down move it 10 minutes.
To load data that is newer than the page, click **Get the newest data**.

## The map

With a position, fredhub gets the rail lines around you from OpenStreetMap. The heading of Live then shows the distance to the
nearest main line and its name. The backgrounds are OpenStreetMap, Esri (gray) and CARTO (Positron and Dark Matter, with a key), each light and dark. The
OpenStreetMap dark style is the light one with inverted colors. Settings and privacy: [configuration.md](configuration.md#map-and-privacy).

The theme of the pages follows your system, or you select light or dark. The map follows the theme.

### Railroad colors

The pages can have the colors of a railroad: Amtrak, BNSF, CN, CPKC, CSX, Norfolk Southern or Union Pacific. Select it in the list
**Railroad colors** below the light and dark switch. On a phone, the list is in **More**. Select **fredhub (standard)** to go back.

- The choice applies to this browser only. Light and dark stay a separate choice.
- The whole menu, the links and the headings change. The menu is the same in light and dark.
- The colors of signals, trains, receivers and the map are the same for each railroad.
- Some colors are approximate. [Railroad colors](technical/web-ui.md#railroad-colors) gives the source of each color.

fredhub is not affiliated with any railroad. The names are trademarks of their owners.
