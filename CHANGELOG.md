# Changelog

All notable changes to fredhub are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/) (0.x: minor versions may change behaviour).
The JSON message format has its own `schema` number, raised only when it changes incompatibly.

Each version starts with one sentence that says what it brings. These marks show what to look at before an update:
**Breaking** (a setup, a script or an API client can stop working), **Database** (stored data changes), **Setting** (a new or
changed setting) and **Update** (something to do). Entries use the file names and page names of their version.

## [Unreleased]

### Changed
- Railroad colors: the whole sidebar has the colors of the railroad, not only its top. On a phone, the tab bar and **More** have them too.
  The sidebar is the same in light and dark. The page next to it follows the light and dark switch, as before.

## [0.44.0] - 2026-12-31

A button that brings the Live map back to the receiver, less CPU for ITC decoding, and corrections for radios with two locomotive numbers.

### Added
- Live: the map has a button "Go to receiver", with a house on it. It goes back to the position of the receiver and to the first zoom.

### Changed
- fredd uses less CPU to filter ITC channels, especially when the power gate is off. Thanks to @ryanwoolley for this change
  ([pull request 10](https://github.com/jschmall/fredhub/pull/10)).

### Fixed
- ITC: fredhub reads the tower ID messages that start with the byte `8a`. Before, it kept them as raw data. Only a few messages in each 10,000
  have this byte. Its meaning is unknown.
- An ITC radio that gives two locomotive numbers at the same time no longer changes from one to the other with each message. Possibly
  two locomotives have the same radio ID. Equipment shows both numbers. Live and Trains always show the same one of the two.
- Hub: a radio with two locomotive numbers no longer gets a new entry in the database for each change. Entries from before stay in the
  database, and the pages show them together.
- Hub API: `/api/itc/locos` gives one row for each number of such a radio, not one for each change.
- Trains: a train shows the number that its locomotive gives on that trip. Before, it could show the number of an earlier trip if the
  locomotive had a new number.

## [0.43.0] - 2026-12-31

A button that centers the Live map on a train, and corrections for locomotive numbers and mile markers.

### Added
- Live: "Go to train" in "Trains now" centers the map on that train. A train with an unknown position does not have this button.

### Fixed
- fredd: if an ITC message names two locomotives, each radio gets the number of its own locomotive. Before, the radio of the locomotive that
  sent the message could get the number of the other locomotive. Thanks to @ryanwoolley, whose measurements helped to find this error
  ([issue 9](https://github.com/jschmall/fredhub/issues/9)).
- Live: signal icons do not cover the mile markers on the map. A mile marker that is too close to a signal is now beside it.

## [0.42.0] - 2026-12-29

Estimated road numbers for NS, CSX, BNSF and Amtrak locomotives, mile markers on the Live map, and a security update of the database library.

### Added
- Live, Trains and Equipment: the number of an NS, CSX, BNSF or Amtrak locomotive before its radio sends it. fredhub works it out from
  the radio ID and marks it "estimated", because it can be wrong. A number from a message always replaces it. NS, CSX and BNSF locomotives did not
  show at all before that message. API: new field `inferred`. Thanks to @ryanwoolley, who found the rules
  ([issue 9](https://github.com/jschmall/fredhub/issues/9)).
- Live: a button "Mile markers" below the map shows the mileposts near you and along your line, from the milepost file of the Federal Railroad
  Administration. It works in the United States, except Hawaii. It is off at first. The hub sends the approximate area to get them, as for the
  rail crossings. With `FREDHUB_MAP=off`, it does not. API: `/api/mileposts`.
- **Setting:** `FREDHUB_MILEPOSTS_URL`, the server for the mile markers. You do not have to set it.

### Fixed
- fredd: the option `--enabled false` works. Before, it gave the error "unexpected argument", and only `FREDD_ENABLED=false` worked. The option
  now always needs a value: `true` or `false`.

### Security
- hub: a newer copy of the database library SQLite (3.54), with the fix for
  [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459). The risk was low, because the hub opens only its own database. The
  database does not change, and you can go back to 0.41.0.
- **Update:** to compile fredhub yourself, you need Rust 1.89 or later. Before, it was 1.80. The images do not need this.

## [0.41.0] - 2026-12-29

A short list on the Live page when there are many trains, a name for each train, and a script that drafts the signal sites of a line from public lists.

### Added
- `scripts/fcc-sites.py`: a draft of the signal site file from the public site lists that the railroads gave the FCC. It finds the positions of
  the signal sites that fredhub received, and estimates their mileposts. See `docs/line-data.md`. Thanks to @ryanwoolley, who found
  that the site numbers agree ([issue 8](https://github.com/jschmall/fredhub/issues/8)).

### Changed
- Example compose file: `FREDHUB_MQTT_USER` and `FREDHUB_MQTT_PASSWORD` in `.env` are now also for the `mqtt:` output of fredd. Before, you had to add
  `FREDD_MQTT_USER` and `FREDD_MQTT_PASSWORD` to the compose file. The README tells how to start MQTT.
- Live: when fredhub hears three or more trains, "Trains now" is a short list with one line for each train. Tap a line to open the full card.
  Parked trains and trains that fredhub did not hear for 10 minutes do not count. The full cards come back when fewer than three trains
  are heard for 2 minutes.
- Live: a train without a locomotive number has its own name on the map, the track diagram and the list. The name is the number of its rear
  device, for example "Rear device 13579", or its direction and record number, for example "Southbound #5271". Before, two such trains
  had the same label.

### Fixed
- Message log and ITC statistics: the types 0x33 and 0x34 both have the name "Signal report". Before, the name of 0x34 had "(FR)", also when the
  Rate column showed HR. Type 0x34 can come at half rate and at full rate. The glossary and `docs/technical/itc.md` are correct now too.
  Thanks to @ryanwoolley for the report and the measurements ([issue 7](https://github.com/jschmall/fredhub/issues/7)).

## [0.40.0] - 2026-12-28

Trains and messages for Home Assistant and other programs over MQTT, and ITC packets that fredd could not decode before.

### Added
- **Setting:** fredd can send its messages to an MQTT broker, for Home Assistant, Node-RED and similar programs. Add `mqtt:HOST:PORT` to `FREDD_OUTPUT`.
  Each type of message has its own topic, for example `fredd/eot`. `FREDD_MQTT_USER`, `FREDD_MQTT_PASSWORD` and `FREDD_MQTT_TOPIC` are optional.
  There is no TLS: use a broker in your own network. See `docs/use-the-data.md`.
- **Setting:** `FREDHUB_MQTT` sends the trains from the hub to an MQTT broker: an event when a train is heard, comes, passes or is gone, and the
  trains near now with the minutes to the next one. Home Assistant makes the sensors by itself. The default is off. `FREDHUB_MQTT_USER`,
  `FREDHUB_MQTT_PASSWORD`, `FREDHUB_MQTT_TOPIC` and `FREDHUB_MQTT_DISCOVERY` are optional. The first three are also in the example `.env` and
  compose files.

### Fixed
- fredd: ITC packets longer than 71 bytes now decode. Before, all of them failed. Almost all of them are messages from one
  radio to one other radio (type 0x70). On our test recordings, 445 of 569 such packets now decode, and no other packet is lost or different. You see more of these messages
  in the message log, and sometimes a locomotive that was not named before. The database grows a little faster.
- fredd: ITC packets with a length that is a multiple of 12 bytes now decode. Before, all of them failed. A real base timing packet of 60 bytes
  (type 0x07) confirms the fix. We did not see other such lengths.
  Thanks to @ryanwoolley for the fix and the recording ([pull request 5](https://github.com/jschmall/fredhub/pull/5)), and for the notes on the
  long form of type 0x07 ([pull request 6](https://github.com/jschmall/fredhub/pull/6)).

## [0.39.0] - 2026-12-25

An easier first installation with a file for the settings, faster pages that notice a dead connection, arrival times on lines without imported data,
and an optional web port in fredd.

### Added
- Live: a train on a line without imported data has an estimated arrival time ("in about 6 minutes"). fredhub works it out from the usual time
  between the signals and the pace of the train. A train that is late at the next signal gets no arrival time.
- Hub API: on such a line, a train has `line.minutes_to_next` and `line.pace`.
- Live page: a new fredhub without a receiver shows the first steps, with links to **What can I hear?** and **Setup**.
- Hub API: each source in `/api/config` has `seen`. It is false when this receiver never sent something.
- **Setting:** `FREDD_HTTP` opens a small web port in fredd: `/metrics` for Prometheus, `/healthz`, and `/api/messages` with the latest messages as JSON.
  It operates without the hub. The default is off. When it is on, `FREDD_OUTPUT` can be empty.
- New guide `docs/use-the-data.md`: get the data into your own programs, Prometheus or alerts, also from fredd without the hub.
- **What can I hear?** knows ACE, MARC, Sounder and Virginia Railway Express.
- Data packs: a pack can have `any_order`, for a line whose group numbers are not in the order of the track.
- `/api/live` sends `{"kind":"alive"}` each 10 seconds. API clients can ignore it.
- **Setting:** an example file for the usual settings, [.env.example](.env.example): which receivers are on, their dongles, gain, frequency error, station name,
  web port and version. The example compose file reads it. Without a `.env` file, its values are the same as before. A compose file from before this
  version does not read the new names. See [The file .env](docs/configuration.md#the-file-env).
- Hub API: `/api/config` has `files`, the hash of the web page files. `/api/tracks` and `/api/crossings` have an ETag.

### Changed
- A signal site without a name shows as "Signal site 40", not as a number of 12 digits. The full number is in the technical details of the site.
- The pages open faster on a slow connection. The browser keeps the page files, and loads the code of a page when you open the page.
- An open page loads again by itself after an update of fredhub, also in the app on the Home Screen. Text that you write on a page is not lost:
  the page then waits until you open another page.
- The track diagram, the signal history and the graphs are drawn for the width of your screen. Their letters keep the same size on a phone, a tablet and a computer.
  Before, the letters were smaller than 6 px on many phones and tablets. The signal history fits on a phone without a sideways scroll.
- On a touch screen, buttons, filters and fold titles are at least 40 px high. The smallest letters on the pages are 11 px.

### Fixed
- **Setup** gives lines for the file `.env`. Before, it gave lines to add to the compose file. The example compose file already has these names,
  so `docker compose` stopped with `mapping key "FREDD_ENABLED" already defined`. For an older compose file, the page tells which two lines to replace.
- Install guide: each backup gets a folder of its own. Before, a second backup went into a folder inside the first one, and a restore gave you the old data.
- A page that fredhub cannot show, for example in the first seconds after a start, tries again automatically.
- The pages notice a dead connection. After 30 seconds without a message they show "No connection", connect again and load the new data.
  Before, a page could show "Connected" and old data, for example after a phone changed its network.
- On a phone, the top bar shows "No connection" when the page has no connection to fredhub. Before, only the "More" list showed it.
- A receiver that you did not set up does not count as "does not report" any more, and gives no warning on the pages.
  Before, a new fredhub showed "3 receivers do not report" and "They come back automatically".
- Live map: when a signal covers a rail crossing, the box of the signal has a button that opens the crossing.
  On a phone, the box of a signal scrolls. Before, it was longer than the map.
- Trains: a train gets no length when its signals stayed at stop for a long time after it. Before, the data had lengths of 9 to 12 miles.
  Trains that are already in the list keep their values. A very short train shows "less than 0.1 miles", not "less than 0 miles".
- The import of a data pack refuses mileposts that are not in the order of the track. Before, only `scripts/data-pack.py` did this check.

## [0.38.1] - 2026-12-25

Trains leave the Live page when their rear device is silent, also when a front device still sends commands to it.

### Added
- `/api/trains/active` and the `train` live messages have `eot.first_ms`, `eot.heard_ms` and `eot.motion`: the first and the newest message of the rear device
  itself, and whether the newest one reports motion.

### Fixed
- Live page: a train leaves the page 10 minutes after the last message of its rear device, unless a signal, a remote locomotive or a locomotive radio still
  reports it. Before, commands from a front device to that rear device (HOT) kept the train on the page, sometimes for days.
  A train whose rear device is silent for 10 minutes can leave the page and come back.
- Live page: "The rear of the train moves" tells what the newest message of the rear device says, and only when it is less than 10 minutes old.
  Before, one earlier message with motion was enough.
- Live page: the brake air pressure shows the time of its message. A time from an earlier day shows its date.
  "First heard" is the first message of the rear device, not of the front device.

## [0.38.0] - 2026-12-25

fredhub can work as an app on a phone, and a new list tells which railroads it can read.

### Added
- fredhub can work as an app on a phone. Add it to the Home Screen: it has an icon and opens in full screen, without the bars of the browser.
  The pages keep clear of the notch and the home bar. It still needs a connection to your fredhub. See [App on a phone](docs/pages.md#app-on-a-phone).
- [Railroads](docs/railroads.md): a list of the railroads that use the train-control radio, and what fredhub can read of each one today.

### Changed
- Live page: the list "Other locomotives" is now "Locomotives, train unknown". The sentence below the title is gone.
- On a phone, the text in search and input fields is larger. Before, an iPhone zoomed in when you selected a field.

### Fixed
- The sidebar scrolls when the screen is low, for example on a phone held sideways. Before, you could not get to its last entries.
- The box of a crossing says "County road" for the code "Co Rd" of the inventory. Before, it showed "Co Rd".
- Page **What can I hear?**: Conrail Shared Assets shows that it uses the train-control radio. Before, it showed "Unknown".
- Page **What can I hear?** knows five more railroads that use the train-control radio: Belt Railway of Chicago, Brightline, Florida East Coast,
  Kansas City Terminal, and Terminal Railroad Association of St. Louis. Before, it showed only their marks, such as "BRC", and "Unknown".

## [0.37.0] - 2026-12-25

Live is easier to use on a phone and keeps stopped trains on the list, and "What can I hear?" takes your location, a ZIP code or a street address.

### Added
- **Setting:** `FREDHUB_LIVE_DISTANCE_MI` sets how far away Live shows a train that comes nearer: 1 to 100 miles. The default stays 15. The track diagram
  shows the same distance. In the example compose file, you can set it in `.env`. A compose file from before this version needs the new line.
- Page **What can I hear?**: the button **Use my location** uses the location of your phone or computer. It shows only when the address of your fredhub starts
  with `https`. You can also write a ZIP code or a street address in the United States. The U.S. Census Bureau gives the position. Your browser
  sends it the ZIP code. Your fredhub sends it the address, and does not store it.
- Hub API: `POST /api/place` gives the position of an address. See [Position of an address](docs/technical/http-api.md#position-of-an-address).
- Hub API: `/api/config` has `approach_max_mi`, the value of this setting.

### Changed
- Live page: the buttons **Radio towers** and **Rail crossings** are below the map, not on it.
- Live page, **Rail crossings**: the dots are larger when you zoom in. Before, they kept one small size. The map key says "Crossing Vehicle" and "Crossing Pedestrian".
- The pages have an icon in the browser tab. Before, the browser asked for one and got an error (404).

### Fixed
- Page **What can I hear?**: the lines of CN, CPKC and other railroads in Canada show no train-control radio. Before, CN and CPKC showed "Yes" there.
  In Canada, only BNSF uses it.
- Live page: a train with signal sites that passes and then stops near the receiver stays on the list as "Still nearby". Before, it was gone from 5 minutes
  after it passed until it counted as parked, 30 minutes after the stop.
- Live and Playback, on a phone or tablet: a double tap on the map zooms in. Before, some browsers did this only when the two taps were very fast.
- Live page, **Rail crossings**: a click on the center of a crossing opens the box with the street. Before, the rail line took the click.
  The dots are now above the rail lines.
- The box of a crossing shows the kind of road in words, for example "Local city street". Before, it showed codes of the inventory, such as "Ls".
  It has no line **Road** when the inventory has no value ("NA" or "TBD").
- `/api/stats` and `/metrics` could take more than 5 seconds with a large database, after a start and one time each hour. The hub now counts the stored messages when
  it starts, and does not count all of them again when it deletes old data. A request in the first seconds after a start can still wait for the first count.

## [0.36.0] - 2026-12-25

fredhub plays the trains of the last 24 hours again, shows parked trains and rail crossings on Live, and can have the colors of a railroad.

### Added
- **Railroad colors**: the pages can have the colors of Amtrak, BNSF, CN, CPKC, CSX, Norfolk Southern or Union Pacific. Select the railroad
  below the light and dark switch, or on a phone in **More**. Each railroad has a light and a dark version. The colors of signals, states and
  the map do not change. The standard look stays the default, and each browser keeps its own choice. fredhub is not affiliated with any railroad.
- New page **Playback**: it shows the trains of one rail line in the last 24 hours again, on a map and a track diagram. It has play, pause, four speeds and a
  time bar. You can use it with a keyboard and on a phone.
  - A train has the mark "Measured" only when its front passes a signal site. Between two signal sites, the mark is "Estimated".
    fredhub then assumes a constant speed.
  - Before the first signal site of a train and after the last one, the page shows no place.
  - A list has the trains that fredhub heard without a place at that time.
- Hub API: `/api/playback` has the trains and signals of one line for 24 hours or less. See [Playback](docs/technical/http-api.md#playback).
- Live page: a train whose rear device reports no motion for 30 minutes shows as **Parked**. It stays on the list, on the map and on the track
  diagram while fredhub hears the device. When it moves, it is a usual train again, also when parked trains are hidden.
- Live page: a train that was parked and moves again stays on the list until fredhub does not hear its rear device for 10 minutes. This is also
  true if it passed the receiver before it stopped. The page tells until when the train was parked.
  If it passed the receiver before, it shows as "Moves away" with the distance, or as "Position unknown". A signal that changed while the
  rear device did not move does not place the train.
- Live page: a button in **Trains now** hides or shows the parked trains. The browser keeps the choice. They show at first.
- Live page: a new button **Rail crossings** on the map shows the road crossings near the receiver and along your line, with the street, the town and
  the crossing number. The layer is off at first. The data is the public crossing inventory of the Federal Railroad Administration: only
  open, public crossings at road level. Some crossings have no position there, and some positions are not exact.
- **Setting:** with a position and the map on, the hub now asks a server of the U.S. government (`data.transportation.gov`) for the crossings, once a
  month and when your line changes. That server sees the approximate area. `FREDHUB_MAP=off` stops this too. The new optional setting
  `FREDHUB_CROSSINGS_URL` is the address of the server.
- Live page: **Trains now** tells which street the front of a train is near, from the nearest rail crossing. While the exact place is not known, it
  tells the street and the time of the last signal that the train passed. Trains without a known place show no street.
- Hub API: `near` (`street`, `city`, `crossing`, `ms`) in `/api/trains/active`.
- Hub API: `/api/crossings`, the rail crossings near the receiver.
- Hub API: `parked` (`since_ms`, `last_ms`) for a parked train in `/api/trains/active` and in `active` of `/api/trains/{id}`.
  `was_parked` (`since_ms`, `last_ms`, `heard_ms`) for a train that moves again. `none.position` can be `moved_after_stop` or `front_without_rear`.
- `scripts/data-pack.py` makes a rail data pack from the two exported files of a line, and does a check of a pack. The check finds wrong numbers,
  positions out of the area, mileposts that are not in order, values without a source, and text that looks like an email or an internal address.
  See "Make a data pack" in `docs/line-data.md`. There is no public collection of packs yet.

### Changed
- The message at the top of the pages, for a receiver that does not report, now says that the map **of Live** is off. The map of Playback stays on.
- Live page and `/api/trains/active`: a rear device that never moved is on the list after 30 minutes, as a parked train. It was not on the
  list before. A parked train has no arrival time, and it stays where it stopped.

### Fixed
- The boxes of the map (radio towers, signals) have readable labels in dark mode.
- A train keeps its place and its direction during a long stop. Before, it lost them when less than 10% of the messages of its rear device
  reported motion.
- Train details, **Movement of the train**: the chart did not show a signal change that is not the rear of the train, if the change was not late.
  It now has a cross, and the text below the chart tells how many there are.
- On a phone, the map of the Live page does not show at the bottom of the other pages any more.

## [0.35.0] - 2026-12-24

fredhub shows which signal changes are not the rear of the train, and a new installation also decodes the ITC channels that the radio towers name.

### Added
- Hub API: `clear_rear` for each entry of `passages` in `/api/itc/waysides/history`. It tells if the signal change is the rear of the train.
  It is null for an old record without this value.
- On a phone, the **More** menu shows the version of fredhub.

### Changed
- **Setting:** `docker-compose.example.yml` now sets `FREDD_ITC_ADD_CHANNELS: "true"` on `fredd-itc`. A new installation also decodes the
  ITC channels that the radio towers name, if the dongle can receive them. The default of fredd is still `false`.
  If you have an installation and want this, add the line to the `fredd-itc` service in your own compose file.

### Fixed
- Signals: the rear line of a train had signal changes that are not the rear of that train. They now have a dashed marker apart from the line.
  The table of the trains that passed shows "Not the rear of this train, not used" for them.
- Train details, **Signal sites passed**: a signal change that is not the rear keeps its time and has the note "Not the rear of this train".

## [0.34.0] - 2026-12-24

fredhub imports rail data packs, lets one signal have its own direction, and marks HOT status requests that are probably a repeat.

### Added
- Rail information: one signal can have its own direction. Use the new optional column `signal_directions` in the file for signal sites,
  for example `2=falling`. The other signals follow `first_signal`, as before. Files without the column work as before and do not delete
  the value. The export has the column if a site uses it. After a change, fredhub builds all trains again.
- Signals, "Learned from the trains": a signal that does not agree with your files shows the value for this column.
- Hub API: `signal_directions` (`n`, `facing`) for each site in `/api/itc/waysides` and `/api/itc/line`.
- **Database:** new column `signal_directions` in the table `itc_waysides`. A rollback to 0.33.0 or 0.32.0 is possible. They do not use the
  value, and all signals follow `first_signal` again.
- Message log, **Front devices**: the mark "probably a repeat" on a status request that came approximately 1.1 seconds after the same request.
  A radio repeater probably sent it. This is not confirmed. All messages stay in the list, and the counts do not change.
- Hub API: HOT messages in `/api/raw/hot`, `/api/live` and the messages of a visit have `probable_repeat_of` (the `id` of the message
  before) when they are probably a repeat.
- Signals page: **Data packs**, in **Rail information**, imports a file with the mile markers, positions and directions of one line that another person
  made. The file can also have `signal_directions` for a site. It shows what changes before you install it, and it can remove the pack. What you imported yourself always comes first and does not
  change. It needs `FREDHUB_INGEST_TOKEN`. There is no public collection of packs yet. See [Data packs](docs/line-data.md#data-packs).
- The commands `fredhub --import-pack FILE` and `--remove-pack RAILROAD:LINE` do the same.
- Hub API: `GET /api/itc/packs`, `POST /api/itc/packs/import` and `POST /api/itc/packs/remove`. `/api/itc/waysides` has `from_pack` and `milepost_c`, and the
  `lines` of `/api/itc/waysides/history` have `line_pack`.
- **Database:** two new tables, `packs` and `pack_sites`, and a new column, `itc_waysides.milepost_c`. A rollback is possible: 0.33.0 and 0.32.0 ignore them and keep
  your imported values. Remove the packs first, else older trains can keep values from a pack.
  The first start after 0.33.0 does not build the trains again.

### Changed
- Signals page and **Export a line**: an approximate mile marker keeps its `~`. For mile markers that you imported before, import the file again.

### Fixed
- Live: a signal site that sent its first message while the page was open could show its signals for the wrong direction until a reload.

## [0.33.0] - 2026-12-24

fredhub shows trains from the signals also on lines without imported rail information, from what it learns from the trains.

### Added
- Live, Trains and the train page show trains from the signals also on a line without rail information, from what fredhub learns from
  the trains. The direction is "towards" a signal site, because the signals do not show north or south. It is estimated. Such a train has no
  mile markers, speed, length or arrival time. It needs some days of trains, and a railroad with known signal codes (today: Union Pacific).
  Imported rail information is always used first.
- On such a line, fredhub finds where the trains pass the receiver from the times when rear devices are nearest. Then a train
  gets its time at the receiver, its rear device and its locomotives (marked "possible"). Until then, the rear device can be a second train in the list.
- Hub API: a train record on such a line has `line.learned`, `line.minutes_left` and `direction.towards` (`wiu`, `name`), and `direction.value` is
  null. New codes in `none`: `no_mileposts`, `no_compass`, `place_not_known`, `too_far_time`. Records of the last day get them, older ones do not change.

### Changed
- Trains page: the direction filter is hidden when no train in the list has a north, south, east or west direction and no rail information is imported.

## [0.32.0] - 2026-12-23

fredhub follows trains on more than one line, learns signal directions from the trains, exports line data, and keeps old locomotive visits after an update.

### Added
- **Setting:** `FREDD_ITC_ADD_CHANNELS` (default `false`): the ITC receiver also decodes the channels that the radio towers near you
  name, not only the channels of `FREDD_ITC_CHANNELS`. The dongle must receive them without a new center frequency.
- Receivers page, fredd log and stats (`itc_missing_channels`, `itc_added_channels`): the channels that radio towers name and the
  receiver does not decode, and the channels that it added.
- Signals page: **Rail information** shows, for each line that fredhub hears, what is missing to find trains from the signals: mile
  markers, positions, directions, the meaning of the signal codes, or the position of the receiver. It has the first lines of the
  import files to copy. Live and Trains link to it when they have no trains for one of these reasons.
- More than one line near the receiver: trains on each line up to 3 miles away get a time at the receiver, an arrival time, speed,
  length, rear device and locomotives. Before, only trains on the nearest line got them. Live draws each line on the map, with a track
  diagram of its own. When a rear device or a locomotive fits trains on two lines, fredhub joins it to neither and says so.
  This needs rail information for each line. It applies to trains of the last day and later; a new import of the lines applies it
  to all stored trains.
- Hub API: `/api/itc/line` has `more` (the other lines near the receiver) and `line.name`. In `/api/config`, each of the `lines` near the receiver has
  `station_milepost` and `station_off_m`.
- Signals page: **Learned from the trains**, in **Rail information**. fredhub estimates the order of the signal sites of a line, the
  direction of each signal, and the end of the line that each train went to, from the times when signals change. No import is
  necessary, but the meaning of the railroad's signal codes must be known (today: Union Pacific). What is not clear stays unknown. It
  cannot find mile markers or compass directions. Imported directions are always used first, and the card shows where the trains do not agree
  with them. Live and Trains do not use the learned data yet.
- Hub API: `/api/itc/lines/learned` has the same data.
- Signals page: **Export a line**, in **Rail information**, downloads the signal sites and the directions that you imported for a line, as
  files that the import reads. They do not have your position, trains, times, or sites that you only heard.
- Hub API: `GET /api/itc/waysides/export` and `GET /api/itc/lines/export` give the same files. No token is necessary, as for the other reads.
- fredd: the statistics have `lost_s`, all the time of lost samples in seconds, also from losses too short for `overflows`. The
  Receivers page shows it at “Lost data”, and `/metrics` has `fredhub_decoder_lost_seconds`. For RTL-SDR and `rtltcp:` inputs. The
  meaning of `overflows` does not change.
- **Setting:** `FREDHUB_ALLOWED_HOSTS` has the names under which the hub answers. It is empty at first, which allows all names. See
  [Network](docs/configuration.md#network).

### Changed
- **Breaking:** fredd and Hub API: in the ITC packets, `kind` of a radio in `fields.radios` is now `locomotive`, `wayside`, `base` or `unknown`, for
  every railroad. Before, it was `up_loco`, `amtrak_loco`, `up_wayside`, `base` or `other`. The new field `railroad` (`up` or `amtk`) is there
  when the radio ID shows the railroad. A script that reads these names must change. An older hub works with the new fredd, and the
  new hub with an older fredd. No change to the database.
- **Breaking:** `/api/trains` with `hours` alone and `/api/dpu` return the newest 1,000 trains at most. `truncated` tells when there
  are more. For all train records, use the list parameters with `offset`, or `format=csv`. Before, a month could need a lot of
  memory and time.
- **Database:** the hub deletes the index `frames_pass`, because another index does the same work. A rollback is possible: 0.31.0
  makes the index again at its start.
- Trains faster than 90 mph: the signals now give a track, speed and arrival time for trains up to 125 mph. Before, such a train was missing. A train
  at 79 or 90 mph is less often split into two. This is tested with made-up trains only: no recording has a train over 90 mph. It applies to
  trains of the last day and later; a new import of the lines applies it to all stored trains.
- The Doppler speed (still not shown) uses the distance of the line that the train is on. When two main lines are near, the line is
  not known and the distances give different speeds, there is no speed: `speed.none` = `line_not_known`.
  `FREDHUB_TRACK_DISTANCE_M` still sets one distance for all trains.
- Hub: `/api/stats` and `/metrics` answer faster with a large database: the hub counts only the messages that are new since the last
  request, and all of them after it deletes old data.
- Hub: a search for an ITC packet by ID or channel on the Message log page looks at one day for each page. When there are older
  messages, “Older” goes on with the day before. Before, a search by ID stopped after the last day, and a search for a quiet channel
  read all packets. The API paths `/api/raw/itc` and `/api/itc/packets` do the same: follow `next_before` until it is `null`, also
  when a page is empty.

### Fixed
- **Database:** three new tables, `itc_radio_visits`, `itc_radio_visit_bases` and `itc_loco_radios`, and ITC model version 6: the hub makes the ITC
  data again once from the stored packets at the first start. This takes some minutes with a large database (2 minutes for 3.7 million
  packets on a desktop computer). The pages work and new messages are stored meanwhile. Copy the database before the update. A rollback to 0.31.0 is possible. It makes the ITC data again too, and
  deletes locomotive visits older than `FREDHUB_ITC_RAW_DAYS`. After a rollback, trains can point to visits that are gone until you
  import the line data again, and the packet counts of locomotives are too high. A copy of the database from before the update avoids this.
- Live drew a train on another line at the same mile marker of the nearest line, on the map and on the track diagram. It could also say
  "Moves away" for such a train by mistake.
- Signals showed the direction names of the nearest line for a line without rail information.
- Hub: a locomotive of a railroad whose radio IDs fredhub does not know had no visit before the message with its number, and earlier visits were
  missing. Now its visits start at its first message. A locomotive whose number is cut off in the message also gets a visit, with the
  number unknown. A radio that gives no locomotive address stays an unknown radio, because it can be a signal.
- Hub: an update with a new ITC model deleted locomotive visits, base handovers and radio sightings older than
  `FREDHUB_ITC_RAW_DAYS` (7 days by default). They now stay. Only the newer ones are made again.
- Hub: after such an update, trains no longer point to locomotive visits that are gone, and the packets of a locomotive and the
  messages of a wayside are not counted twice or lost.
- Hub: `received` in `/api/stats` and `fredhub_messages_received_total` in `/metrics` counted a packet with an ITC beacon twice. The
  numbers rise a little more slowly now.
- Hub: when it built the train records again at the start, it could begin before the saved railway lines were loaded. Those records then had
  no distance to the track, so no Doppler speed (`speed.none` = `no_track_distance`), until the next time they were built.
- Hub: line data that you import while the train records are built again now counts for all of them. Before, a part of the records
  could keep the old line data.
- Hub: when the OpenStreetMap server does not finish the query for the railway lines, the hub keeps the map that it has, writes the
  reason to the log, and asks again after some minutes. Before, it kept an empty or partial answer for 30 days, so the map had no
  lines and the speed no distance to the track. A hub that has an answer without lines asks again after the update.
- Hub: a message with a number that is too large for the database is refused and counted as `rejected`. Before, it caused the error
  `db insert failed` in the log, or an EOT message was stored for the device `-1`.
- Hub API: `/api/trains/{id}` (page Train details) finds the visit of a locomotive that had more than 1,000 visits after it, and
  reads less data for each train.
- Hub: the list of one ITC message type with few messages opens at once with a large database. Before, the hub read all stored
  packets.
- Hub: it deletes old ITC packets in small steps, and stores new messages between them. Before, one large delete, for example after
  a lower `FREDHUB_ITC_RAW_DAYS`, stopped the storing of all messages until it was done.
- Hub: the CSV file of the Trains page needs little memory also for a long time range: the hub reads the records in steps while it
  sends the file. Before, 36,500 records needed about 1.5 GB. The limit of 100,000 records is gone.
- fredd: `FREDD_GAIN=0` with an RTL-SDR (`rtlsdr:`) gives the lowest gain of the tuner. Before, it gave automatic gain.
- fredd: a TCP output (`json:tcp:`) sends the messages that still wait at the end of a recording and when fredd stops, like the UDP
  output. Before, they could get lost.
- fredd: a UDP output works with a hub name that has an IPv6 address only, and tries the other addresses of a name when it cannot
  send to the first one.
- Trains page: “Show technical columns” and “Other records” also work after you leave the page and come back.
- Web pages: when a page loads slowly and you go to another page, the late answer does not change the new page any more.
- Map: the page opens faster in a large city, where there are thousands of tracks. The name of a track is now at the pointer.

### Security
- **Breaking:** a page of a different web site cannot open the live socket (`/api/live`) of your hub any more. Programs that are no
  browser are not affected. If your proxy changes the header `Host` and sends no `X-Forwarded-Host`, set `FREDHUB_ALLOWED_HOSTS`, or
  the pages get no live messages.
- Hub: it keeps at most 1,000 ITC base stations. When there are more, those with the fewest beacons go first. Before, a program that
  sends made-up beacons could fill the database, the memory and the map.
- Hub: the web pages have a content policy: the browser runs only the scripts of the hub, and gets data and images only from the
  hub, the map servers and the rail map.
- Hub: it accepts 512 connections at a time, a request must arrive in 60 seconds, and a connection without data ends after 5
  minutes. Before, a program that opens connections and sends nothing could stop the pages.
- Hub: only one setup code is checked at a time, for all clients together, so a wrong code costs one second for all. A setup code
  works for one save. The hub writes a new one to the log at the restart after the save.

## [0.31.0] - 2026-12-22

Ready images replace the build at the installation, a new page saves the settings of the place, and the hub also takes messages during long jobs.

### Added
- New page **Setup**: saves the position, the name of the place, the time zone, the map choice and the speed units, without a change to
  the compose file. It asks for a code that fredhub writes to its log at each start, then fredhub restarts itself. The page also shows
  which receivers send reports and which have decoded a message, and has the lines for the compose file to copy.
- **Setting:** a value in the compose file still applies before a saved one, and the page cannot change it. An empty value counts as
  not set.
- **Database:** a new table, `settings`. A rollback is possible: the older version ignores the table and the saved settings.
- Hub API: `GET` and `POST /api/setup`.
- Ready images for amd64 and arm64: `ghcr.io/jschmall/fredhub` and `ghcr.io/jschmall/fredd`. A build on your own computer is no
  longer necessary. The source of the Debian packages in them, and of rtl-sdr, is in the images with `-source` after the version.
- fredhub and fredd images: the licence texts of their parts are in `/usr/share/doc/fredhub/` and `/usr/share/doc/fredd/`.
  The licence label of the fredd image now also names the GPL of rtl-sdr.
- `scripts/test-fredhub-image.sh` and `scripts/test-fredd-image.sh` test an image without a radio.
- Hub: `/api/stats` (`queue`) and `/metrics` (`fredhub_messages_dropped_total`, `fredhub_queue_messages`) show the messages that wait
  to be stored and those lost because too many waited. `POST /api/ingest` answers 503 in that case.

### Changed
- **Database:** Train model version 4: the train records are made again once at the first start. A rollback is possible: the older
  version makes them again too.
- The compose example no longer sets `FREDHUB_SPEED_UNITS`, so the page Setup can change it. The default is the same.
- The compose example uses the ready images instead of a build. An existing compose file with `build:` still works.
- **Setting:** `FREDHUB_VERSION` in the file `.env` selects the version of both images in the compose example.
- Hub: `docker stop` ends the hub in some seconds, also while a page is open or while it gets the rail lines.
- fredhub image: it now builds on a plain Debian 13 system and is much smaller. The compose file, the settings, the data folder and
  the ports stay the same. A rollback is possible. Tested on amd64 and arm64.
- fredhub image: the log lines no longer start with a time and `[fredhub]`, and the start messages of `s6` are gone. For the time of
  each line, use `docker compose logs -t fredhub`.
- fredhub image: when the hub stops with an error, the container stops too, and Docker starts it again if the compose file has a
  `restart` line, as the example has. Before, the hub started again inside the container.
- fredd: ITC decoding uses less CPU time while there are messages. The decoded messages are the same.
- fredd: `syncs` in the reports of the ITC decoder, and `fredhub_decoder_syncs` in `/metrics`, now count each start word once. Before,
  they counted it again for each block of samples while the message arrived, so the new numbers are much lower.
- fredd: EOT, HOT and DPU decoding uses about half the CPU time or less. The decoded messages are the same.
- Hub: page files and API answers from 1 KB are sent with gzip to browsers and programs that accept it. The first page loads about one
  third of the bytes. A program that does not ask for gzip gets the same answers as before.
- Web UI: a page in a hidden tab no longer loads data, moves its clocks or draws. It keeps its live connection and shows the current
  data at once when you come back. After more than 30 seconds it also connects and loads again, so nothing is missing after a phone
  or a computer was asleep. "Show new messages" in the message log pauses in a hidden tab and then loads the newest messages.
- Web UI: Trains, Train details, Equipment, Signals and Receivers load again when the connection to the hub comes back, as Live did.
- **Breaking:** fredhub image: programs that the hub does not use, such as `curl`, `python3` and `s6`, are gone. `sh` and `bash` are
  still there.
- fredd image: it now builds on a plain Debian 13 system and is less than half the size. It needs no change in the compose file or
  the settings. The rtl-sdr version (2.0.2) and the way it reads USB stay the same. Tested with a real RTL-SDR dongle on amd64: 72
  minutes of ITC with no samples lost, and it comes back after a crash and after the dongle is disconnected (done in software).
  Tested on arm64 without a dongle. Not tested on a real Raspberry Pi, with an Airspy or with SoapyRemote.
- fredd image: a stop takes less than a second (it took about three), also while fredd waits for its next start.
- fredd image: a command after the image name (`docker compose run fredd-eot rtl_test`) runs alone. Before, fredd ran next to it and
  could hold the dongle.
- Hub: an update of the train records no longer searches all stored records, so its time does not grow with their number.
- Hub: ITC packets that arrive within one second are stored together, so the disk gets about 70% less data. After a crash or a loss of
  power, up to about one second of ITC packets can be missing, or more if the hub was busy with a long job. A normal stop stores
  everything.
- Hub: `/api/stats` no longer holds up the other pages while it counts the stored messages. All parts of an answer are now from the same
  moment, also when new messages are stored meanwhile.

### Removed
- **Breaking:** fredd image: the input `soapy:driver=rtlsdr` does not work any more. Use `rtlsdr:` with the serial number.
- **Breaking:** fredd image: programs that fredd does not use, such as `curl`, `python3` and `s6`, are gone. The `rtl_` programs,
  `SoapySDRUtil` and `bash` are still there.

### Fixed
- fredd: a DPU command that is sent a second time, with a mark in its header, was dropped as damaged. It is now decoded. The new
  field `repeated` in the DPU message is true for such a copy. The meaning of the mark is inferred from one recording.
- Without a name for the place, the pages said "Trains near station now". They now say "the receiver", as the documents tell.
- An update that makes the train records again, or an import of line data, removed the signal sites, speed, length and locomotives of
  trains older than `FREDHUB_ITC_RETENTION_DAYS` (90 days), because the data for them is no longer stored. These older records now stay
  as they are. A rollback is possible, but an older version can still remove these details when it makes the records again.
- The length of a train was sometimes much too long or too short (such as 14 miles), when a signal site was missing next to the
  receiver or when something else kept a signal red. fredhub now does not use these signal times. Without a good time, there is no length.
- Receivers page: one report with text in a number field stopped the page for all users for about 5 minutes. The hub and the page now leave
  out such a field.
- fredd: one audio or IQ sample that is not a number (NaN or infinity) stopped the EOT and HOT decoding until the next start. fredd now
  reads such a sample as 0. This applies to float audio over UDP and stdin, to float WAV files, and to SoapySDR.
- fredd: with one DPU channel and an input that stops between transmissions (rtl_airband with `continuous = false`), a DPU message came
  only with the next transmission. It now comes at once. With two or more DPU channels, fredd still waits 1 s to drop copies.
- fredd: when the name server did not answer, each message over UDP stopped the decoder for about 10 seconds, and signal was lost. fredd
  now sends UDP separately from the decoding and uses the last known address of the hub. When more than 1024 messages wait, it drops
  new ones and writes that to the log.
- Hub: when the clock of an ITC receiver was ahead, one visit of a locomotive could become many. The hub now takes the time of arrival
  for a packet that comes from the future.
- Hub: after an internal error (a panic) the hub could continue to run without storing anything, while its health check said that all was
  well. The hub now stops with exit code 101, and Docker starts it again if the compose file has a `restart` line, as the example has. The
  reason is in the log.
- A rear device or a distributed power train that is heard for more than about 6 hours got a new start time, part name and train ID
  again and again, and links to it stopped working. It now keeps its real start and one ID, and its page shows the whole time. Links
  made before still find the train. A train that stays for more than a day also keeps its end time up to date.
- Hub: messages were lost, or got a receive time that was up to half a minute late, while the hub was busy with a long job: the first
  minutes after an update, a rebuild of the train records or a delete of old data. The hub now takes each message at once, notes its
  time and stores it when the database is free. All pages, also `/healthz`, stopped during such a job; they now answer.
- Hub: one EOT or HOT message with a number in the field `raw` stopped all updates of the trains for up to 36 hours. While it was
  stored, the hub could also not make all train records again, as some updates of fredhub need. The hub now refuses such a message
  and counts it as rejected. If one is already stored, the hub does not use it for trains, and writes this to the log at most once
  per hour. fredd does not send such messages.

### Security
- Hub: one large UDP message with a special content could stop fredhub. The JSON library is updated to the version that corrects this
  (RUSTSEC-2026-0650).
- Live page: the brake air pressure from a message went on the page as it was. A sender on the UDP port could put a script on the page.
  The page now shows only a number.
- Hub: receiver reports with made-up names could fill the memory. The hub now keeps the last report of at most 256 receiver channels. A
  channel that reports always keeps its place. The hub refuses a report longer than 32 KB. It counts the reports that it does not keep
  as rejected.

## [0.30.0] - 2026-12-22

A new page tells which railroads and radios you can hear at a position, and empty pages say why they are empty.

### Added
- Empty pages now say why they are empty: a receiver sends no report, a receiver is on but fredhub has no messages from it, the
  meaning of the signal codes is not known, the rail information is missing, or the filters hide everything.
- Signals page: a note when fredhub does not know the meaning of any signal code that it heard on this line.
- New page **What can I hear?**: for a position, it lists the railroads near it and what each receiver can probably hear, also when the
  answer is "nothing". Your browser asks the public rail map of the U.S. Department of Transportation, only when you select the button.
- API: `map_off` in `/api/config`, true with `FREDHUB_MAP=off`.

### Fixed
- Train details: the chart "Movement of the train" drew the rear of the train one signal site too far back, so the train looked much
  longer than its length. The rear is now at the correct site. The chart draws no rear point where the rear is not known: after the
  last signal site, next to a signal site that is missing, and for a signal change that did not come from the rear of the train.
- Train details and Signals: the time when the signal behind the train changed back is now called "Signal changed back", not "Rear
  passed". At that time the rear is at the next signal site.
- Message log: an empty list always blamed the filters, also when no filter was set.
- Equipment page: a list that did not load looked like an empty list. The page now shows the error.

## [0.29.0] - 2026-12-22

The carrier frequency of end-of-train messages is more accurate, as a preparation for the speed from the rear device.

### Added
- EOT: `freq_quality` in each message from an SDR tells how steady the carrier was. It is low when reflections disturbed the signal.
- API: `disturbed` in `bursts`.

### Changed
- **Database:** `frames` has a new column, `freq_quality`. A rollback is possible: the older version ignores the column.

### Fixed
- EOT: `freq_offset_hz` changed by about 8 Hz with the contents of the message. It is now correct to about 1 Hz for a steady signal.
- The measured speed from the rear device (`doppler_trial`, still hidden) does not use messages that reflections disturbed. Without
  them, and with the correct frequency, fredhub can measure the speed of more trains.

## [0.28.0] - 2026-12-22

A train that stops near the receiver now stays on the Live page.

### Added
- API: `nearby` in `/api/trains/active`, for a train that passed and then stopped near the receiver.

### Fixed
- Live page: a train without signal data that stopped near the receiver after it passed went away after 5 minutes. It now stays, as
  "Still nearby", until its rear device has not been heard that near for 10 minutes.

## [0.27.0] - 2026-12-21

Each end-of-train message now tells if it came from the train itself or from a repeater, which makes the time when the rear passed better.

### Added
- EOT: `repeater` in each message tells if the train itself sent it, or if a repeater on the ground sent a copy. Train details and
  the Message log show it. This idea and the meaning of the bit come from [xng](https://github.com/airframesio/xng). Thank you!
- API: `via` (`direct`, `repeater` or `unknown`) in `transmitters` and `bursts`.
- API: `doppler_trial`, a measured speed from the rear device that is not shown yet.

### Changed
- The speed from the rear device is hidden until it agrees with the speed from the signals on at least 10 trains.
- **Breaking:** API: `settled_bursts`, `keyup_step_hz` and `keyup_only` of `transmitters`, and `settled` and `keyup_hz` of `bursts`
  are removed. Use `via`.
- **Database:** `frames` has a new column, `repeater`. The hub makes its train records again once, at the first start. A rollback
  is possible: the older version ignores the column.

### Fixed
- The speed from the rear device was measured mostly on repeater copies. A repeater does not move, so these speeds were wrong. Now
  only messages that come directly from the train count, for the speed and for the time when the rear passed.
- The time when the rear passed is better for stored trains too, because the strongest messages of the train are no longer left
  out. On a copy of real data the length from the rear device now differs from the length from the signals by 0.12 miles
  (median) instead of 0.94. Some stored trains get a different time, length or rear device.
- Train details: the graph of the radio frequency data is readable in the dark theme and on a phone.

## [0.26.0] - 2026-12-21

More train-control (ITC) and head-of-train (HOT) messages decode, and the battery charge of end-of-train units is correct.

The decoding improvements come from the work of Kevin Elliott, taclane and the other contributors of
[xng](https://github.com/airframesio/xng), the decoder of the Airframes project. Thank you! Details are in
[NOTICE.md](NOTICE.md).

### Added
- ITC: bases and remotes are found by their position in a packet, not by ID prefix, so other railroads' radios work too. Control
  packets (CNTL) give the sequence, the total and every radio served (`grants`). Before, one in five of those radios was missed.
- ITC: unicast packets have `segment`, `priority` and `segments`. `frag` and `len` stay as they were.
- HOT: `chaining` and `message_type` (together the old `header`, which stays).
- EOT: `battery_used_pct`.
- A logo, in `docs/images/`.
- Forms on GitHub for reception reports, bugs and corrections. The README links to them.
- Documentation: links to the ITC capture kit, for recordings from other areas.
- New versions get a release on GitHub, with their text from this changelog.

### Changed
- ITC: weak packets decode better (coherent detection, an idea from xng): 5,350 good packets on the test recordings instead of 4,743.
- HOT: a command whose first block is damaged is read from one of its two repeats: about 7% more commands on real recordings.
- **Database:** the hub rebuilds its ITC tables once at the first start, from the stored packets. A rollback is possible: the
  older version rebuilds them again.
- Documentation: a short README with "Will it work where I live?", and separate guides for install, configuration, line data,
  the pages and troubleshooting. Positions and arrival times outside the first line are described as work in progress. New demo
  screenshots. Technical documents moved to `docs/technical/`, old plans and mockups to `docs/archive/`.
- Documentation: the page about line data says that it is optional and experimental, and that the file formats can
  change.
- This changelog covers all versions in one style, with marks for updates and links that compare the versions.

### Fixed
- **Breaking:** EOT: the battery charge was read one bit off and as charge left, but units send the charge used. An
  almost empty battery showed a high `battery_charge_pct`. `battery_charge_pct` is now the charge left, and `null` when the unit sends no valid value. Frames
  stored by older versions keep their old values.
- Documentation: the Doppler shift of EOT is about 1.4 Hz per mph across a pass, not 3 to 3.4. The speed calculation was correct.
- **Update:** Documentation and `docker-compose.example.yml`: build the images with `docker compose build fredd-eot
  fredhub`, then start with `docker compose up -d`. The old instruction `docker compose up -d --build` can fail, because
  three services share one image.

## [0.25.0] - 2026-12-21

The web pages use plain words, and a new page explains them.

### Added
- Web UI: explanations open in a text box with the mouse, a tap or the keyboard, so they also work on a phone. A link in
  the box opens the word on the words page.

### Changed
- Web UI: all pages use plain words. The plain name comes first and the technical name (EOT, HOT, DPU, ITC, wayside)
  comes second or in a text box. All shared words are in one file, `js/words.js`. The new page "What do these words
  mean?" (`#/words`) explains each word and gives its old name.
- Web UI: the menu has new names. "Waysides" is now "Signals", "ITC network" is "Train-control radio", "Decoders" is
  "Receivers", and "Raw data" is "Message log". The addresses of the existing pages and the API did not change.
- Web UI: one text tells if all receivers operate. It replaces the four source chips. Times use a 12-hour clock, and
  seconds show only on pages with technical data.
- Live: each train has a sentence that tells where it is and when it arrives. Its state is "On the way", "Here now",
  "Just passed", "Moves away" or "Position unknown". Technical values are in "Technical details". The line diagram is
  now the "Track diagram", and the map key has plain signal names.
- Trains: the table shows time, direction, locomotives, speed and length. "Show technical columns" adds the other
  columns, and "Other records" shows records that are not a train.
- Train details: plain labels and short explanations. The evidence and the technical values are in sections that open.
- Equipment: the tabs are "Locomotives", "Rear devices" and "Remote locomotives". Radio data is in "Technical details".
- Signals: the list "Signals now" comes first and the history chart comes after it. A key explains the signal colors.
- Train-control radio and Receivers: each page starts with a short introduction. Labels are plain, and the technical
  names stay next to them. Rows of radio towers open to show more data.
- Message log: plain column names and message types with the technical code. Rows open to show codes and parity.
- Documentation: `docs/glossary.html` has the words of the pages, their old names and the technical terms.
  `scripts/js/build-glossary.mjs` makes it from `js/words.js`, and a test fails when the two do not agree.
- Web UI: the map no longer shows the radio towers (ITC bases) at first. Select "Radio towers" on the map to show them;
  the browser remembers the choice.
- Live: a train length of more than 4 miles shows as "Not reliable", and a length with a large error as "less than N
  miles". The values in the API did not change.

### Removed
- Web UI: some table columns. "Earlier today" on the Live page has no EOT, DPU and sources columns. The tables on
  Equipment have no radio ID, visits, number source, brake pipe and HOT polling columns; the details of a unit have this
  data. The menu does not count the receivers that are not live.

## [0.24.0] - 2026-12-21

An easier example compose file, a better automatic center frequency, and small corrections of the web pages.

### Changed
- `docker-compose.example.yml`: choose decoders and dongles only. Every decoder has `FREDD_ENABLED` and lists the
  frequencies it receives; `FREDD_CENTER` and the default sample rates are commented out, with the values fredd uses by
  itself. Existing compose files keep working.
- fredd: the automatic center covers more channel sets: DPU channels of both bands on a wideband SDR without both `eot`
  and `hot`, probes further from the main channel, and other ITC channels. It keeps the channels away from the SDR's DC
  spike where that is possible. The usual EOT, HOT, DPU and ITC setups keep their center, and `FREDD_CENTER` still
  overrides it.
- fredd: when the enabled channels do not fit one SDR and `FREDD_CENTER` is not set, the error says so and names the
  settings to change.
- Web UI: the auto / light / dark switch is three equal parts over the width of the sidebar (and of the phone's "More"
  sheet), no longer bunched at the left.
- Web UI: the Live page's header gives the distance to the nearest main line (else the nearest track) and its name, from
  the OpenStreetMap rail data: "Live - Nearest Line 850m (0.53 mi) - Example Subdivision". The line, milepost and
  direction text beside it and the text under the map are gone; under the map only a problem with the rail data is
  shown.

### Fixed
- Web UI: on a phone, the map no longer covers the open "More" sheet or the tab bar, and its symbols no longer take
  taps meant for them.

## [0.23.0] - 2026-12-21

The map gets the railway lines along the whole line, not only around the station.

### Changed
- Railway lines from OpenStreetMap: besides the circle around the station (`FREDHUB_TRACKS_RADIUS_M`), the hub fetches
  the rail within 2 km of the station's line along its whole length, in the same Overpass query, so the map draws the
  whole line on the rail, not only its part near the station. Fetched again when the line's waysides change (checked
  every 5 minutes), for example after a line or wayside import. `/api/tracks` has `corridor_m` and `corridor_points`. A
  cache from an older version is shown until the first fetch with the corridor replaces it.
- Privacy: with line data, the hub also sends the positions of the line's waysides to the Overpass server (at most 200,
  rounded to about 10 m), not only the position of the station. `FREDHUB_MAP=off` stops these requests.

## [0.22.1] - 2026-12-21

The line on the map follows the rails, the map key is shorter, and the ITC base symbols have their style again.

### Added
- Documentation: `docs/glossary.html` explains the terms, labels and abbreviations of the web pages.

### Changed
- Web UI: the station's line and the train bands on the map follow the OSM railway lines between waysides, no longer a
  straight segment from wayside to wayside. The route prefers main line over sidings, yards and spurs; a wayside more
  than 300 m from any fetched rail (e.g. beyond `FREDHUB_TRACKS_RADIUS_M`) keeps the straight segment.
- Web UI: the map key is one line, each term capitalized, in the order Proceed, Approach, Restricting, Stop, Dark,
  Unknown, ITC Base.
- **Update:** `docker-compose.example.yml`: the decoders send frames to the hub only, no longer also to stdout, where
  every frame landed in the container log (hundreds of MB a day with ITC). Statistics and errors are still logged. Add
  `,json:stdout` to `FREDD_OUTPUT` to see frames in `docker logs`. An existing compose file does not change by itself:
  remove `,json:stdout` there.

### Fixed
- Web UI: the ITC base symbols on the map and the "show all bases" button drew black: their styles were removed with the
  old pages in 0.20.0. The beacon ring, the map note and the dark OSM tiles had lost theirs too.

## [0.22.0] - 2026-12-19

Tools that get public rail data for the wayside files. The programs did not change.

### Added
- `scripts/fetch-rail-data.py` (development tool; the hub does not run it): `fetch` gets one line's public data into a
  folder: FRA crossings and FRA milepost points through the Socrata API, NTAD rail lines and their nodes through the
  BTS ArcGIS service. Paging, retries, a cache and a manifest (source, query, time, rows per file). Milepost points get
  the subdivision of the nearest NTAD main line. `sidings` compares NTAD siding ends with the control points of a
  wayside import file. `--test` runs the unit tests (made-up responses, no network).
- `scripts/wayside-positions.py`: `--fetched DIR` reads that folder; `--mileposts-subdiv REGEX` keeps the milepost
  points of one NTAD subdivision.

## [0.21.0] - 2026-12-19

More accurate train records: fewer false radios, better lengths and better times.

### Changed
- Web UI: the map credits (OpenStreetMap, Esri, CARTO, Leaflet) fold behind an (i) button at the bottom right
  of the map: one click shows them with their links, the next hides them.
- ITC parser: an ID found at payload byte 3 of a CNTL or byte 6 of an ACK is no longer read as a radio. That byte
  belongs to the sender (it takes nearly all 256 values, with the two bytes after it), so it gave false locomotives and
  bases; no bound radio is ever at those places. The hub drops them too when an older fredd still sends them. On a real
  database (26 h): radios without a road number 20 → 8, visits 294 → 240; the test recordings still give 120 of 120
  locomotive addresses.
- Train model: a locomotive visit heard at one base only (no handover), of a radio joined to a train whose waysides or
  joined visit it overlaps or comes within 60 min of, is a fragment of that train's presence: it joins that train
  (record field `fragments`, its part `visit:ID`) instead of a "Locomotives only" record of its own, and does not widen
  the train's span. A visit with a handover of its own, or further away, stays apart. On a real database: locos_only
  records 151 → 88.
- Train model: block clears give the length, the rear and the end of a track's span only when they are the rear passing:
  at an intermediate signal unless later than 3 times the track's median intermediate delay (at least 10 min), at a
  control point (a wayside with a switch, whose signals rest at stop and clear for the next route) only within 1.5 times
  that median (at least 2 min more), and never at a control point when the track has no intermediate clear. A late clear
  no longer stretches the span, "In range" or the Live page's newest evidence. Each wayside of a record says
  `clear_rear` and `control_point`. On a real database: spans stretched by a late clear 1 → 0, records with a block
  length 14 → 13.
- Train model: a locomotive visit that hands over back and forth between bases (the shuttle rule) for 3 h or more is a
  unit working near the station: when its handovers fit more than one train it joins none, and the note "fits N trains:
  not joined" (with "a local or yard unit") goes on its own record instead of on every train it fits. With one train
  only it still joins it (possible), as before. On a real database: train records noting an ambiguous radio 15 → 4,
  largest "fits N" 15 → 2.
- Hub: a wayside repeats a new state every 4 s for 120 s, then about every 15 min. Each wayside change now stores the
  wayside's packet before it and the transmissions heard in the 130 s after (new columns `prev_ms`, `burst_n`,
  `burst_ms` of `itc_wayside_changes`), so the train model knows how much earlier than first heard it may have happened:
  0 when its burst was heard, up to the missed part of a short burst, and any time since the previous packet when it was
  first heard in a single packet (a keepalive: about 3 % of the changes on a real database).
- Train model: sharper head times. A drop that may have come earlier is placed at constant speed between the nearest
  well-timed passages on either side, inside its window (`head_ms`; `head_heard_ms` when it moved, `head_window_s`);
  tracks chain across such a drop instead of splitting there; a block clear first heard in a keepalive is not the rear.
  On a real database: 22 heads with a window over 8 s, 4 re-timed (38-166 s earlier), 9 more clears not taken as the
  rear, one more passage kept in its track.
- `scripts/wayside-mileposts.py`: applies the line's milepost equations (`--equation BACK=AHEAD`): without
  them the speed across an equation was too high and no train passed the steady-speed check; spreads are in
  real miles. Leaves out heads first heard late (`--max-window`, default 8 s). `--records FILE` reads records
  from a file instead of a hub.
- `scripts/wayside-positions.py`: `--mileposts CSV` adds the FRA milepost points (Rail Mileposts layer: one
  point per whole milepost, no subdivision column, so only points of the railroad and state that snap to the
  line in milepost order are kept), `--mileposts-for approx` uses them only for approximate (`~`) mileposts;
  `--test` checks the reader on made-up rows.
- Train model: a head time at the station is extrapolated past the end of a track only when no wayside of the line lies
  between that end and the station (the train would have dropped it: it started or stopped in between). On a real
  database: one of 2 extrapolated heads goes.
- **Database:** Hub: ITC model version 4 and train model version 2: the visits, wayside history and train records are
  built again from the stored data at the first start. Most ITC packets are stored for `FREDHUB_ITC_RAW_DAYS` only
  (default 7), so locomotive visits that are older can be incomplete or missing afterwards. Copy the database first if
  you need them. 0.20.0 can open the database, but builds the data again too.

## [0.20.0] - 2026-12-19

New Decoders and Raw data pages. The old pages and three old API endpoints are gone.

### Added
- Web UI: the Decoders page (`#/decoders`): one tile per source (EOT, HOT, DPU, ITC: live or not, since when,
  which fredd; DPU per band), the table-view banner, one card per fredd instance (live or not, up since, input,
  sample rate, gain, PPM, centre, CPU, overflows and reconnects, the carrier offset from ITC beacons; per
  channel: MHz, realtime, power or gate duty, frames since start, check fails, last stats), fredd-itc's receiver
  over the last hour (packets, CRC fail, gate duty, offset; per channel the floor, gate duty, CRC fails per
  10 min and share), what is stored (the old Dashboard's counters, linked to Raw data), the newest probe matches,
  and "What the pages show now" (each field group shown, hidden or table view). A source that is not live and has
  nothing to show is left out and named once ("Not set up"). A stopped fredd's figures are its last report,
  greyed; one switched off (`FREDD_ENABLED=false`) says so.
- Web UI: the Raw data page (`#/raw/{eot,hot,dpu,itc,probe}`): stored rows newest first, 100 a page ("Older →"),
  filters in the route (`#/raw/itc?type=0x05&channel=220.1375&id=…`, `#/raw/eot?unit=&pass=`,
  `#/raw/dpu?train=&addr=&channel=`, `since`, `until`). EOT frames folded into bursts; ITC packets with a
  one-line summary per link type (wayside address with its aspects and switches, unicast source → destination
  and road number, beacon base, channel and use, CNTL/QSTAT/ACK radio IDs) that opens to the parsed fields with
  their confidence, the payload with the IDs in bold and the decoder's error counts; DPU messages in words, and
  the DPU trains (`#/raw/dpu?by=train`, the page before 0.20.0 at `#/dpu`). An opt-in live tail per tab
  (off by default), throttled to 10 rows a second; rows beyond that are counted as skipped, so a busy ITC channel
  cannot freeze the browser (300 packets a second for 10 s: 10 rows a second shown, longest frame 33 ms). A tab
  is shown while its decoder is live or something of it is stored; the tail only for a live decoder.
- Hub: `GET /api/raw/{kind}` (eot, hot, dpu, itc, probe): one page newest first (`limit`, `before`, `next_before`) with
  the filters above; a filter the kind does not take is refused (400). `limit` is 100 by default and at most 500.
- Hub: the live socket's `itc_packet` topic takes `type=` (link types, numbers or names, `wayside` = 0x33 and
  0x34) and `channel=` (MHz, Hz or ITC channel number), and sends only the packets that match.
- fredd: the stats message carries `cpu_pct` (CPU of the fredd process, % of one core, Linux) and, for an SDR
  input, `sample_rate`, `gain_db` (null = auto) and `ppm`. The Decoders page leaves them out for an older fredd.
- `scripts/demo-feed.py`: made-up decoder traffic (stats, EOT, HOT, DPU, ITC) for a local hub, for screenshots.
- `scripts/wayside-mileposts.py`: estimates the milepost of waysides without one from the records' passage times
  between two known waysides (steady-speed trains only; median, spread, trains; `--test` runs on made-up data).

### Changed
- Web UI: every page names the station by `FREDHUB_STATION_LABEL` ("Head at Hilltop", "At Hilltop", "No trains near
  Hilltop", the reasons for a missing value, the Trains sort and the ITC base distance) instead of "station".
- Web UI: the Decoders nav entry counts the decoders that reported and are not live now.
- README: the pages, the Raw data API and the new stats fields; screenshots renewed from the demo database.
- Hub: `/api/live` answers 400 when it cannot read `type=` or `channel=`.

### Removed
- Web UI: the pages from before the redesign (`js/legacy/`, `css/legacy.css`) and the old Dashboard. Their
  routes land on the new page for the same thing: `?view=old` on Trains, Train, Equipment, EOT unit and Waysides
  → the page itself; `#/trains?kind=dpu` and `#/dpu` → `#/raw/dpu?by=train`; `#/raw/eot?by=pass` and `#/passes`
  → `#/raw/eot`; `#/pass/{id}` → `#/raw/eot?pass={id}`; `#/train/{unit}/{start}` → the record holding it, else
  `#/eot/{unit}`; `#/dpu/{id}` → the record holding it, else `#/raw/dpu?train={id}`.
- **Breaking:** Hub API (used only by the old pages; each now answers 410 Gone naming its replacement): `GET
  /api/bursts` (EOT/HOT unit passes with frames: use `/api/raw/eot` and `/api/raw/hot`), `GET /api/frames` (newest
  frames: `/api/raw/eot`, `/api/raw/hot`), `GET /api/trains/{unit}/{start_ms}` (an EOT presence:
  `/api/trains/lookup?part=eot:UNIT:START_MS`, which gives the `id` for `/api/trains/{id}`). No field of the other
  endpoints was removed: the ones the old pages read are also read by a new page, a script or a test, or documented to
  stay until 1.0 (the top-level EOT-presence pair of `/api/trains`).
- Web UI: the graphs on the old page of a DPU train (throttle and pressures of the remote locomotives). The messages
  with these values are on the Raw data page.

### Fixed
- Hub: finding the first ITC packet after a time read the whole packet table (`MIN(id), MAX(id)` in one query): 70 ms at
  0.9 M packets on every unfiltered `/api/itc/packets` and Raw data page, now under 1 ms (a real database: first page 72
  → 3 ms, 20 pages back 1.5 s → 41 ms).

## [0.19.0] - 2026-12-19

A page with statistics of the ITC network, and pages that do not wait for the train model.

### Added
- Web UI: the ITC network page (`#/itc`), over 1 h, 24 h or 7 d: tiles (packets a minute with fredd-itc's CRC fail
  share and gate duty, bases heard and how many within 10 mi, channels active, locomotives now, the receiver offset
  from beacons with "FREDD_PPM ok" or "check FREDD_PPM"); the traffic by link type per 10 min (stacked: CNTL, wayside,
  QSTAT, the rest); the bases (beacon channel, distance from the station, beacons, utilisation, the latest base timing
  offset and sequence, link types, last heard; base IDs heard 10 times or fewer without a beacon listed apart as
  probably misread); the channels (packets a minute, a sparkline over the range, bases, floor, gate duty, CRC fail,
  last heard); and the link types (packets, share, what the parser reads with its confidence, a link to the packets).
  ITC not live: the last known values greyed, with their time ("ITC not live since …"), without "Locomotives now"
  and with the range's packet rate; fredd-itc's numbers are its last report, left out when there is none.
- Hub: `GET /api/itc/stats?hours=` (A8): packets per link type per 10 min, per channel (packets, bases heard, last
  heard, packets per bucket, fredd-itc's packets, CRC fails, floor and gate duty) and per base (link types, channels,
  beacons, distance, the newest beacon and base timing fields, last heard), and each fredd-itc's last ITC stats. `hours`
  is 1 to 192, default 24. Fields in docs/design.md, "ITC network stats".
- **Database:** Hub: the network stats are stored (new tables `itc_stat_buckets`, `itc_rx_buckets`, `itc_rx_last`, kept
  8 days), so they stay across restarts. Packets are counted as they are stored; at the first start of 0.19.0 the stored
  packets of the last 8 days are counted once (about 800,000 packets in 3.9 s on a real database).

### Changed
- Hub: the API's GET handlers read through 3 read-only database connections, so a page no longer waits while the train
  model holds the database (WAL). On a real database with full model updates running back to back, `/api/units` took at
  most 3.8 ms instead of 250 ms.
- Documentation: `ui-design.md` explains that the busiest radios without a road number are not radios but one varying
  byte of CNTL and ACK packets that was read as an ID.

## [0.18.0] - 2026-12-19

A page that shows the signals of the line over time.

### Added
- Web UI: the Waysides page (`#/waysides`): one lane per wayside of the line, highest milepost on top, coloured
  by aspect over the range (30 min, 2 h, 12 h, 24 h; upper half the signals facing one way, lower half the other,
  by the line data), with the station between the lanes and each train passing as a path through its heads (a
  link to the Train page) and its block clears behind; a block clear that came long after the head is drawn
  apart (◌, "not the rear": the signal stayed at stop for something else). Below, the table (milepost, name,
  WIU address, signals and switches now, layout with ◇ when inferred and `mismatch`, last change, changes in
  24 h; filters Heard 24 h, All, Changed now, Layout mismatch, No position; search by name, milepost or WIU) and
  the selected wayside's detail: signals with their facing, aspect, code and confidence, switches, position and
  its source, layout, last heard, the trains that passed (head, road number, EOT unit, direction, the signal's
  aspects, block clear, late clears marked) and the change list of the last 24 h. A wayside named
  "intermediate" in the waysides import is shown by its milepost; a filled-in name is shown as it is. A line
  switch when waysides of more than one line are heard. ITC not live: the last known states, greyed, "ITC not
  live since …", and no "Changed now" or "just now"; the trains' road number and EOT unit follow the group rule
  of 0.15.0. A phone opens a wayside's own page (`#/wayside/{wiu}`). The page before 0.18.0 stays at
  `#/waysides?view=old`.
- Hub: `GET /api/itc/waysides/history?line=&since=&until=&wiu=&changes=` (A11): every wayside of a line in one
  call: its changes (the same as `/api/itc/waysides/{wiu}`, in the same order), its aspect lanes (`segments`),
  and the trains that passed it from the stored records (`passages`, `trains`) with late block clears flagged
  (more than 3 times the train's median delay after the head, at least 10 min). Default: the station's line,
  the last 2 h; at most 8 days. Fields in docs/design.md, "Wayside history".

### Changed
- Tests: the replay tests keep the replay's packets as text and build each message when it is inserted. Three
  copies of the replay as parsed messages took about 2.9 GB, and with the other replay tests running at the same
  time the hub's test run swapped on a 4 GB machine (126 to 260 s); it now takes about 16 s.

## [0.17.0] - 2026-12-19

A page that lists the locomotives and EOT units heard at the station.

### Added
- Web UI: the Equipment page (`#/equipment/locos`, `/eot`, `/dpu`): every unit the site has heard, the list and the
  selected unit side by side (a phone opens the unit's own page, `#/loco/{radio}` or `#/eot/{addr}`). Locomotives:
  road number ("no number yet" for a radio heard without one), "now" while on an active train (a dot while heard on
  no train), radio, last heard and serving base, visits, trains, where the number came from; filters Heard 24 h /
  All / Imported, not heard, railroad, search by road number or radio ID. The locomotive's detail: railroad, number
  source, its radio bindings over time and the same number on other radios (numbers are reused), first heard,
  packets, and its days as one timeline: one row per train (the visit with the base handover and the visits of the
  same presence that did not hand over, linked to the Train page), "fits N trains" once for a unit near all day, and
  runs of visits on no train. EOT units: last heard, trains, polling by HOT, brake pipe range; the detail lists the
  unit's train records and latest passes. Each tab stays while its decoder is down (chip dashed, "not live now");
  "now" needs ITC live; the HOT polling column is left out while HOT is down and no listed unit was polled. DPU
  units are not listed: the tab says why (addresses not shown to stay with one unit). The pages before 0.17.0 stay
  at `?view=old`.
- Hub: `/api/itc/locos` adds `now` (the open visit, with its base and train), `serving_base`, `trains` and
  `fits_notes` per binding, and `without_number` (radios heard with no road number) (A9).
- Hub: `/api/itc/locos/{radio}` links each visit to a train by radio and time, not only by the joined visit:
  `link` is `joined`, `fragment` (the radio is joined to a train no more than 60 min away: one presence split into
  several visits), `fits` (the model noted the radio fits N trains) or null, with `record_id` (the visit's own
  locos_only record); adds `trains` (with `visits_joined` and `fragments`), `fits`, `number_history`, `now`,
  `serving_base`, `first_ms`, `packets`. The join rules and the stored records do not change (A9).
- Hub: `/api/units` adds `trains`, `records`, `last_train`, `hot_frames`, `last_polling_ms`, `min_pressure` and
  `max_pressure` per unit; `/api/units/{addr}` adds `trains`, `last_polling_ms` and `hot_frames` (A10).
- Development: `scripts/ui-dev.sh HUB --api DIR` serves `/api/{path}` from `DIR/{path}.json` when the file is
  there (answers of the new code on an older hub's data, from the ignored test `prod_equipment`).

### Changed
- Hub: `/api/itc/locos/{radio}` returns 200 visits by default, not 100.

## [0.16.0] - 2026-12-19

A new page for each train, with a chart of time and position.

### Added
- Web UI: the Train page (`#/train/{id}`): the train's name (road numbers in handover order, else its EOT unit or
  DPU train), state and direction, source chips; tiles for the head at the station, the speed there (with ≠ and
  the Doppler speed when they disagree), the length (block clearing, and EOT after the head), the rear at the
  station (EOT closest approach) and the time in range; the **time and position chart** (time across, mileposts
  up): the head passing each wayside, the block clear behind the rear, the train between them, the station line,
  the EOT's closest approach with its error, and drawn dashed with their error bars the extrapolated parts (an
  active train's head and rear now, a head at the station extrapolated past the end waysides); block clears that
  came long after the head are drawn apart and left out of the rear line. Then the locomotives (handover, join
  confidence, ≠ when a visit runs the other way), the direction evidence ("6 of 7 sources agree"), the rear of
  the train (brake pipe chart, motion, Doppler speed, transmitters, the carrier offsets behind "Show Doppler
  data"), head end and power (HOT commands; DPU lead and remotes, "452 band not live"), the waysides passed
  (aspect change, block clear, leg speed) and the notes from the join (ambiguous locomotives and EOTs, an EOT
  joined while the train approached) with the reasons for every missing value. A decoder's sections are shown
  while it is live, or for a past record while it recorded something (chip dashed); an active record follows
  the live decoders strictly. Updates when the record changes. The page before 0.16.0 stays at
  `#/train/{id}?view=old`.
- Hub: `/api/trains/{id}` adds the record's `class` and the list's reasons, and the rest of A5: a reason in `none`
  for every value the Train page shows (`rear`, `length_eot`, `transmitters`, `motion`, `waysides`, `legs`, and
  for records without a track or an EOT the ITC and EOT values), per wayside the signal's aspects before and after
  (`from_aspect`, `to_aspect`), a continuous milepost (`mp_cont`), the leg speed or why not, and why a block clear
  is missing; `join_notes` (the join notes as objects), the line's direction names, and `active` (state,
  position, ETA) while the train is in range.
- Hub: `/api/trains/lookup?id=` finds the record that holds the train of a record id that went away (its parts
  changed: a wayside track first heard from a later wayside, or a model rebuild), by a part in common or a track on
  the same line and direction over the same time; before, an old link went to the record nearest its time, which
  could be another train.
- Development: `scripts/ui-dev.sh HUB --records DIR` serves `/api/trains/{id}` from files (records of an older hub
  run through the new code by the ignored test `prod_records_detail`).

### Changed
- Hub: record ids are never handed out again (SQLite gave a new record the id of a deleted last one, so an old
  link could open another train). The ids that go away are kept, with their parts and times, in the new table
  `train_records_retired` (pruned with the records).

## [0.15.0] - 2026-12-19

A new list of trains with search, filters and CSV export.

### Added
- Web UI: the Trains list (`#/trains`): every record of the train model, newest first by its time at the
  station (head at the station, else the EOT's closest approach, else first heard; "not at station" says so),
  grouped by day, with "now" / "soon" on active records. Range Today / 24 h / 3 d / 7 d / Range… (from, to),
  order "At station" or "Last heard", search (road number, EOT unit, radio ID), class chips with counts
  (Trains, Locomotives only, Polling, Idle EOT, DPU only), direction, pages of 100, CSV export, and a footer
  with the ambiguous joins. Column groups by decoder (ITC: direction, locomotives, speed, length; EOT: unit,
  brake pipe, Doppler; HOT: head end; DPU: power). A decoder that is not live has its group left out unless a
  past row on the page recorded a value from it (then its chip is dashed and the active rows' cells stay
  empty). An EOT joined while its train approached is marked "possible" until its closest approach confirms
  it. Every record is listed, also the tracks that the Live page holds back. The old list stays at
  `#/trains?view=old` until the old pages go.
- Hub: `/api/trains` list parameters (A1, A12): `since` / `until` (ms, records whose span overlaps the range), `sort`
  (`anchor`, or `end` as before), `class`, `q`, `dir`, `offset` / `limit`, `format=csv`. The reply adds `total`,
  `counts` per class, `ambiguous`, and on each row `class` (`train`, `locos_only`, `polling`, `idle`, `dpu_only`) and
  more reasons in `none` for the empty cells (A5: `locos`, `direction`, `doppler`, `brake_pipe`, `hot`, `dpu`). `limit`
  is 100 by default and at most 1000; the CSV has all records that pass the filters. Without the new parameters the
  reply is unchanged.
- Hub: `/api/stats` `train_model` adds per-run averages (`full_avg_ms`, `fast_avg_ms`), the last run's times
  (`full_last_ms`, `fast_last_ms`) and the first full update's (`full_first_ms`); the totals stay.

### Changed
- Hub: a record's `locos` are in handover order (a locomotive visit without a handover last).
- Hub: the anchor of a record whose EOT joined early no longer comes from that EOT's closest approach (it did
  not fit the train); the presence times of such an EOT stay in `eot.start_ms` / `eot.end_ms`.
- Web UI: Live loads "Earlier today" again every minute, so a record that the model replaced since the page
  loaded no longer shows there.

### Deprecated
- Hub: the top-level `start_ms` and `end_ms` of a record in `/api/trains` (the EOT presence) go at 1.0. Use `span`,
  `anchor_ms`, and `eot.start_ms` / `eot.end_ms`.

### Fixed
- Hub: the fast update of the open records and the full update could build one train differently: other waysides, record
  ids and locomotives (seen as "Last: …" naming one locomotive and the active card naming others). The fast update reads
  6 h of wayside changes, and a wayside quiet for longer had no earlier state there, so its drop as the next train
  passed went unseen. Both updates now read each wayside's last state before their data. A replay test runs the hub's
  update sequence on a replay with quiet gaps of 7 h and compares the stored records with a full update at every step.

## [0.14.0] - 2026-12-19

The Live page shows trains on the map and on a line diagram.

### Added
- Web UI, Live page full view (ITC, EOT and HOT live): the map beside the train cards, restyled (muted base
  tiles or satellite imagery with Map / Satellite and Bases buttons, OSM rail thin, the station's line thick,
  waysides as two halves for the signals facing each way, coloured and shaped by aspect, a compact aspect
  legend), and each active train as a band from rear to head along the line with an arrow and a label
  (`◀ XR 4417 +3`); a train whose length is not known yet is a short dashed stub.
- Web UI: the line diagram (mileposts left to right, the station as a dashed line, signals facing each way
  above and below the track, trains as bars from rear to head with their position error, "XR 4417 · 47 mph").
  It shows whenever ITC is live, in the table view too; a Flip button swaps its ends. Hidden on phones.
- Hub: `GET /api/itc/line`: the station's line from the imported line data, its waysides in milepost order
  with each signal's facing (the line's `first_signal` rule) and current codes, the milepost equations and the
  station milepost; without a line, `line` is null and `reason` says why.
- Hub: an EOT heard while a wayside track approaches the station joins that track at once (`eot.join` =
  `presence_overlap`, possible) instead of showing as a second row until its closest approach; the join at the
  closest approach confirms it. With two trains approaching, nothing joins early.

### Changed
- Web UI: the Live page switches between the full view and the table view in place when a decoder goes down or
  comes back (after the 5-minute window), without a reload. Without line data the full view stays in the table
  view and says why.
- Hub: the head position of an approaching or passing train is extrapolated between waysides at the speed of its last 3
  waysides (`position.method` = `extrapolated`, `error_mi` at least half the distance moved on), and the state follows
  it: `passing` starts when that head reaches the station (`head_method` = `extrapolated`).
- Hub: the ETA of an approaching train uses the speed of its last 3 waysides only, so a train slowing down
  near the station gets a later ETA; the error floor of 0.13.0 stays.
- Hub: an approaching train more than 15 mi out (`too_far`), or more than 3 mi out and less than 1 mi closer
  than 20 minutes ago (`not_closing`), stays in `/api/trains/active` with `hidden` and `none.position` set; the
  Live page leaves it off the map, the line diagram and "Passing now" and says why under "Passing now".
- Web UI: while ITC is live the table-view banner says that only the map is gone (the line diagram stays).
- Hub: `train` live messages also follow the head position in quarter-mile steps (the band and the bar move
  between waysides).
- Privacy: the Satellite button loads images from Esri. It is off by default.

### Removed
- Web UI: the layer menu of the map, with the OpenRailwayMap layer and the choice of the background. The background is
  the one from `FREDHUB_MAP_TILES`, or the one that this browser selected before.

## [0.13.0] - 2026-12-19

The Live page shows the trains that approach, pass and leave.

### Added
- Web UI: the Live page (`#/`), table view: "Passing now" lists the active trains (state approaching /
  passing / leaving with the ETA at the station and its error, road numbers in handover order, direction,
  wayside speed with its error and a ≠ mark when the Doppler speed disagrees, length, EOT unit with brake pipe
  and motion, head-end link, DPU, waysides passed); in full view the same trains show as cards (the map and
  the line diagram around them come with the full view). "Locomotives heard, not on a train" and "Earlier
  today" (linking to the train page). Fields of a decoder that is not live are left out ("Hidden now: ...");
  a value the decoder did not measure shows "—" with the reason. Updates in place from the live socket.
- Hub: `GET /api/trains/active`: trains approaching, passing and just passed (state, position at the last wayside and
  milepost, direction, speed, ETA at the station with its error, locomotives, EOT/HOT/DPU, sources, reasons for missing
  values) and the locomotives heard on no train. A train is active from its first evidence and leaves 5 minutes after it
  clears, or after 10 minutes without new evidence.
- Hub: live socket messages `train` (new / update / leave), `wayside` (state change) and `loco` (visit, handover,
  binding); `/api/live?topics=itc_packet` also sends every stored ITC packet (off by default).
- Hub: `/api/stats` adds `live_messages` (sent, by kind), `train_model` (update counts and time) and `started_ms`.
- Development: `scripts/itc-replay.py` replays a decoded ITC log into a hub at its own pace, for the Live page.
- Hub: train records have the field `none`, with the reason for each missing value, for example `not_at_station`.

### Changed
- Hub: open train records update within about 5 s of new evidence (a frame, a DPU message, a wayside or
  locomotive change); the full rebuild of the last day runs every 5 minutes instead of every minute.
- Hub: `/api/live` sends the new messages to every client. A client must ignore a `kind` that it does not know.

## [0.12.0] - 2026-12-18

A new frame for the web pages, with new navigation and addresses.

### Added
- Web UI: a new shell (the first step of the UI redesign, docs/ui-design.md): left navigation in three groups
  (Trains: Live, Trains, Equipment; Railroad: Waysides, ITC network; Receiver: Decoders, Raw data), source chips
  for EOT, HOT, DPU and ITC, the view mode ("Full view" while ITC, EOT and HOT are all live, else "Table view"
  with a banner that says which decoder went silent and when), the connection state with a clock in the
  station's zone, the auto / light / dark switch, and on a phone a top bar, a tab bar and a "More" sheet.
- Web UI: new routes for every page (`#/raw/eot`, `#/equipment/eot`, `#/eot/{unit}`, ...). Every route of
  earlier versions redirects to its new place, so bookmarks keep working; old links to a part of a record
  (`#/train/{unit}/{start}`, `#/dpu/{id}`) go to the record holding it. The pages from before keep working
  inside the new shell until their redesign lands; the Dashboard is gone (Live shows the map for now).
- Hub: `/api/config` adds `mode`, `sources.*.since_ms`, `dpu_bands`, `line` and `lines` (direction names and
  the station milepost from the line data), `station_label`, `timezone`, `version` and `now_ms`.
- Hub: `/api/trains/lookup?part=&t=` finds the record holding a part, else the one nearest a time.
- **Setting:** Hub: `FREDHUB_STATION_LABEL` (the station's name on the map; default `station`) and `FREDHUB_TIMEZONE`
  (the zone the pages show times in; default: the browser's). The hub does not start when the zone name has characters
  that are not possible in a zone name.
- Development: `scripts/js-test.sh` (format helpers, redirects and the hide rule with `node --test`, no npm
  packages; `--smoke URL` opens every route in headless Chromium) and `scripts/ui-dev.sh HUB_URL` (serves the
  static files against a hub's API, read-only by default).

### Changed
- Web UI: the browser code is split into ES modules (`crates/hub/static/js/`, no build step) with one
  stylesheet of design tokens for both themes, signal aspects and source colours; all files under
  `crates/hub/static/` are embedded in the binary and served with an ETag.
- Web UI: the map shows only while the EOT, HOT and ITC decoders are all live. Without an ITC decoder there is no map.

### Removed
- Web UI: the summary tiles and the list of the last 24 hours of the Dashboard.

## [0.11.0] - 2026-12-18

One record for each train, made from the data of all decoders.

### Added
- Hub: a train model. One record per train passage at the station joins the EOT presence (with its HOT
  commands), the wayside track (ITC: waysides whose signals drop to stop or restricting behind the head),
  the locomotives (ITC: a base handover near the time the head passes, in the train's direction) and the DPU
  train. Each value says its source decoder and confidence; parts that fit no record clearly stay records of
  their own, and ambiguous candidates are listed in `notes`. Stored in `train_records`, built from the stored
  data at start-up, then the last day again every minute.
- Hub: direction from the wayside sequence, the handovers and each locomotive's base order (`disagree` when they do not
  agree); wayside speed near the station with its error, across milepost equations; train length from block clearing and
  from the EOT closest approach after the head, both estimated with an error; Doppler speed compared with the wayside
  speed (`disagree` when the difference is more than 10 mph and more than 3 sigma).
- Hub: line data (`itc_lines`): what rising group numbers mean, which way signal 1 faces, milepost equations,
  from `fredhub --import-lines FILE` or `POST /api/itc/lines/import` (ingest token). Site data, not in code.
- Hub API: `/api/trains` returns the joined records (the EOT presence's fields stay at the top level, so older clients
  can read the records that have an EOT; `model_ready` false while the model is first built); `/api/trains/{id}` one
  record with its bursts, HOT frames and visits. `/api/trains/{unit}/{start_ms}` is unchanged.
- Hub UI: locomotives, direction and wayside speed columns on the trains page, an "ITC trains" section and a
  page per joined train, all only while the ITC decoder is live.
- Core: link type 0x07 is `base_timing` (length 10 only: base ID, sequence, offset to the base's slot cycle in
  ~4 ms units and in ms, local channel, two unknown bytes; payload L-2 = 8 bytes). Other lengths stay raw. The
  hub reads stored 0x07 packets with the new fields.
- Core: code tables have a `class` column (occupied, proceed); UP 14 and 15 are occupied (inferred).

### Changed
- **Breaking:** Hub API: `/api/trains` also lists trains without an EOT unit. Their `unit_addr` is null and their `kind`
  is `itc` or `dpu`. A client that needs a unit must skip them.
- Hub: train records are deleted after `FREDHUB_RETENTION_DAYS` (default 365), like the frames.

### Fixed
- Hub: EOT bursts are no longer split into a false second transmitter. An EOT carrier reads 200-300 Hz high in the first
  0.3 s of each transmission and settles only after about 0.9 s; short transmissions never settle. Burst offsets now
  come from settled frames, unsettled bursts join the transmitter whose settling range holds them, and the speed fit
  uses settled bursts only. Transmitters gain `settled_bursts`, `keyup_step_hz` and `keyup_only`; bursts gain `settled`
  and `keyup_hz`.

## [0.10.3] - 2026-12-18

Waysides on the map, with their names, positions and signals.

### Added
- Hub: waysides on the map: a point per wayside with a position, coloured by its signals, with a popup (name,
  milepost, devices with aspect names, last change). Hidden while no ITC decoder is live.
- Hub: `fredhub --import-waysides FILE` and `POST /api/itc/waysides/import` (ingest token): name, subdivision,
  milepost, position (with source, confidence and error) and a device layout per WIU address, from a TSV.
- `scripts/wayside-positions.py`: makes that file from mileposts, for any railroad and subdivision, from the FRA
  Highway-Rail Crossing Inventory and OpenStreetMap rail lines, with an error estimate per wayside.
- Core: signal code tables per railroad (`crates/core/data/itc-codes/`), each code confirmed, inferred or unknown.
  UP is the first (all inferred). A code without a name shows as its number.
- Core and hub: wayside device layouts are detected from the status bytes (unused bits zero, no switch in error),
  or set per wayside in the import (confirmed or inferred; `mismatch` when a status does not fit). A site with
  2 switches and 4 signals in 3 bytes, read before as 1 switch and 3 signals, now shows the right devices.
- Waysides page: name, milepost and layout columns.

### Changed
- Core: only link types 0x33 (half rate) and 0x34 (full rate) are wayside status; 0x30-0x32 and 0x35-0x38 were
  misread headers in older notes and are now raw. `/api/itc/packets?type=wayside` finds both types.
- **Database:** Hub: wayside history is read again when a layout or the code tables change; this version rebuilds the
  ITC model from the stored packets once at start-up (model version 3).
- fredd: in `itc_packet` messages, a signal code without a name has the confidence `unknown`, not `inferred`.

### Fixed
- Hub: the raw packet prune waits until a model rebuild is finished, so it no longer deletes wayside packets the
  rebuilt history still needs.
- Hub: `/api/itc/packets?type=wayside` did not find the wayside packets (0x33 and 0x34).

## [0.10.2] - 2026-12-18

ITC packets need much less disk space. The database is converted, and this blocks a rollback.

### Changed
- Hub: ITC packets are stored compactly (typed columns and the payload bytes instead of the message JSON; the parsed
  fields are rebuilt on read), and the table of IDs per packet is gone (a search by ID looks in the payload). Sightings
  are condensed: a run of one radio by one base, link type and channel (gaps of 5 minutes at most) is one row with a
  count. About 74 bytes a packet instead of about 1,090 (2 hours of real traffic).
- **Setting:** Hub: raw CNTL, QSTAT and ACK packets, and wayside packets that changed no state, are kept
  `FREDHUB_ITC_RAW_DAYS` (default 7; 0 = as long as the others); everything else, and the sightings, visits and wayside
  history, `FREDHUB_ITC_RETENTION_DAYS`. About 90 MB a day kept for a week, about 7 MB a day kept for 90 days.
- **Database:** Hub: a database from 0.10.0/0.10.1 is converted in place at start-up (packet ids and locomotives kept,
  VACUUM once, the model rebuilt): about 30 s for 1.5 million packets, during which the hub does not answer. **A
  rollback is not possible:** 0.10.0 and 0.10.1 cannot use the converted database. Copy the database before the update.
- **Breaking:** Hub API: each sighting in `/api/itc/locos/{radio}` is a run with `first_ms`, `last_ms`, `n` and
  `first_packet_id`. These fields replace `ts_ms`, `offset` and `packet_id`.
- Hub API: `/api/itc/packets?id=` without `since` searches only the last day before the newest packet. Stored packets no
  longer have `stream_offset_s`.

## [0.10.1] - 2026-12-18

ITC decoding needs less CPU, and the hub lists ITC locomotives and waysides.

### Added
- Hub: an ITC model built from the stored packets. Locomotives (`itc_locos`): radio ID → road number from the
  locomotive addresses in unicast packets, one row per binding with its time range, never overwritten (a new
  number or a new radio gets a new row and a log line). Sightings of every radio that QSTAT, ACK, ACQ, CNTL and unicast
  packets name; visits per locomotive (`FREDHUB_ITC_VISIT_GAP`, default 10 minutes) with the base handover; waysides by
  WIU address with their latest device status and a history of changes (unknown signal codes stay numbers). A
  database from 0.10.0 is built from its stored packets at start-up. Sightings, visits and wayside history follow
  `FREDHUB_ITC_RETENTION_DAYS`; the locomotive and wayside tables are kept.
- Hub: `fredhub --import-locos FILE` and `POST /api/itc/locos/import` (ingest token) seed the locomotive table from a TSV
  (`radio`, `address`, optional `packets`, `first_utc`, `last_utc`).
- Hub API: `/api/itc/locos`, `/api/itc/locos/{radio}`, `/api/itc/visits`, `/api/itc/waysides`,
  `/api/itc/waysides/{wiu}`, `/api/itc/packets` (paged). `/api/config` gives `sources`: which decoders (eot, hot, itc,
  dpu) sent stats in the last 5 minutes.
- Hub UI: plain "Locomotives" and "Waysides" table pages.
- **Setting:** `FREDHUB_ITC_VISIT_GAP` (default 10): a locomotive that is silent for more than this number of minutes
  starts a new visit.

### Changed
- fredd: the ITC channels share one overlap-save FFT channelizer (one forward FFT per block, then a small inverse
  FFT per channel) instead of a mixer and two FIR stages each. Same filter response and packet times.
  The channelizer alone uses about 1/6 of the CPU (nine channels at 2.4 MS/s, development machine: 15.2% → 2.3% of
  one core); fredd on the synthetic test capture: 32.7% → 19.7% with the gate, with the same 4,738 of 4,743 packets.

## [0.10.0] - 2026-12-18

fredd decodes ITC, the 220 MHz radio of positive train control.

### Added
- Core: ITC (220 MHz PTC radio) receiver for one 25 kHz channel: π/4-DQPSK at half and full rate, tail-biting
  header decoder, RS(16,12) with erasures, CRC-16, and typed link messages (beacon, wayside status, unicast
  with locomotive addresses, and others as raw bytes). Protocol notes: `docs/itc.md`.
- fredd: `FREDD_PROTOCOLS=itc` decodes ITC live from one wideband IQ input (default: 2.4 MS/s at 221.05625 MHz,
  nine channels from 220.1125 to 221.7625 MHz, `FREDD_ITC_CHANNELS`). Each channel has its own mixer and two-stage
  decimating filter to 48 kS/s, and a power gate (`FREDD_ITC_GATE`, on by default) that decodes only while the
  channel carries a signal. Every packet with a good CRC is sent as a new `itc_packet` message with the parsed fields
  and their confidence; beacons are also sent as the `itc` message that 0.9.x hubs read. The stats message adds
  `itc_packets`, `itc_crc_fail`, `itc_gate_duty`, `itc_channels` and `itc_offset_hz` (mean carrier offset of the
  beacons: the SDR's remaining frequency error).
- fredd: RTL-SDR inputs (`rtlsdr:`, `rtltcp:`) are read in their own thread. Samples lost before fredd read them
  (USB overflows, which rtl_sdr does not report) are now counted in `overflows`, and ITC packet times come from
  the arrival time of their samples.
- Hub: `itc_packet` messages on the UDP input. Every packet is stored in the new table `itc_packets` (with the IDs it
  names in `itc_packet_ids`), deleted after `FREDHUB_ITC_RETENTION_DAYS` (default 90). Beacons update the base
  stations, including bases not seen before. `/api/stats` counts the stored packets per link type (`itc_packets`).
- **Setting:** `FREDD_ITC_CHANNELS` (default: the nine channels), `FREDD_ITC_GATE` (default `true`) and
  `FREDHUB_ITC_RETENTION_DAYS` (default 90, 0 = keep all). ITC needs a fredd of its own, without `eot`, `hot`,
  `FREDD_DPU` or `FREDD_PROBE`, and a sample rate that is a multiple of 48000.
- fredd: `iqfile:PATH:cs16` reads files with signed 16-bit IQ samples.

### Changed
- `docker-compose.example.yml`: the ITC service is on. It was only a placeholder before. **Update:** in an existing
  compose file, remove `FREDD_ENABLED: "false"` from it to decode ITC.

## [0.9.2] - 2026-12-15

No more impossible train speeds.

### Fixed
- Hub: no more impossible train speeds (one real pass showed 100.7 mph instead of about 34). The Doppler fit no longer
  fits across a gap of more than 4 minutes in the EOT's bursts at closest approach, and a best fit at the fastest
  speed searched (45 m/s, about 100 mph) now gives no speed ("no clear pass") instead of that limit.

## [0.9.1] - 2026-12-10

ITC base stations on the map, from an outside receiver.

### Added
- Hub: ITC (220 MHz PTC radio) base stations on the dashboard map. Each has a fixed symbol that sends out a ring
  when one of its beacons is received; `"type":"itc"` messages on the UDP input, `/api/itc`.
- **Setting:** Hub: `POST /api/ingest` takes ITC messages over HTTP when `FREDHUB_INGEST_TOKEN` is set (default: empty,
  which means off). Send the token as `Authorization: Bearer TOKEN`.
- `scripts/itc-feed.py` sends the beacons in an OpenITC monitor log to the hub, live or as a replay.

## [0.9.0] - 2026-12-10

fredd decodes the distributed power (DPU) messages between locomotives.

### Added
- fredd: decodes distributed power (DPU) messages between the lead and remote locomotives of a train
  (1200 baud AFSK on 452.925, 452.950, 457.925 and 457.950 MHz). `FREDD_DPU` lists the channels; messages
  are sent as `"type":"dpu"`. Only messages whose checksums pass are sent, and a copy of one message
  heard on a neighbouring channel is dropped.
- Hub: "Distributed power" page with one row per train (channel, lead and remote radio addresses, remote
  throttle and brake pipe), and a page per train with throttle and pressure graphs and every message; "DPU in range" on
  the dashboard; `/api/dpu`; `fredhub_frames{type="dpu"}`.
- **Setting:** `FREDD_DPU` (default: empty). With it, `FREDD_PROTOCOLS` can be empty.
- Hub API: `/api/dpu/{id}` gives one DPU train with its messages.

### Changed
- Hub: the decoders' "BCH failed" column is now "Check failed" (it also counts DPU checksum failures).
- fredd: a channel in both `FREDD_DPU` and `FREDD_PROBE` is decoded as DPU instead of probed.
- **Update:** a channel that moves from `FREDD_PROBE` to `FREDD_DPU` is recorded as `dpu`, not `probe`. Change
  `FREDD_RECORD_CHANNELS` too.

### Fixed
- fredd: the container of a fredd with only `FREDD_PROBE` channels was always unhealthy, because fredd did not write its
  status file (0.7.0 to 0.8.1).

## [0.8.1] - 2026-12-08

fredd recovers by itself when the connection to the SDR fails.

### Added
- `reconnects` in fredd's stats (hub: Reconnects column, `fredhub_decoder_reconnects` metric).

### Fixed
- fredd: a SoapyRemote server restart no longer leaves fredd hung. A stream error (`-2`, e.g. connection reset) or
  another readStream error after start-up now closes the device and reopens it with the same args, after 5, 10, 20,
  40, 60 ... s; after 10 attempts without samples fredd exits so the container restarts it.
- **Setting:** fredd: new watchdog (`FREDD_WATCHDOG_S`, default 30 s, 0 = off): if an SDR call never returns, fredd
  exits with code 3 and is restarted; it also exits 10 s after a stop request that the decode loop can't act on.

## [0.8.0] - 2026-12-07

RTL-SDR dongles are selected by their exact serial number.

### Added
- README: "SDR setups" section (one wideband SDR vs one RTL-SDR per channel, bit packing, SoapyRemote
  bandwidth, non-numeric RTL-SDR serial numbers).
- docs/native-sdr.md: plan for native Airspy and HydraSDR inputs.

### Changed
- **Breaking:** fredd: `rtlsdr:VALUE` now always selects the dongle whose serial number is exactly VALUE, also a numeric
  one such as `01` (rtl_sdr took a number below the device count as an index first). Use `rtlsdr:index=N` to pick by
  position; the default input is now `rtlsdr:index=0`. fredd logs every dongle found (index and serial) and stops with a
  clear message if the serial matches none or several. **Update:** an input like `rtlsdr:0` that meant "first dongle"
  must become `rtlsdr:index=0`.

## [0.7.0] - 2026-12-07

Support for one fredd for each dongle.

### Added
- **Setting:** fredd: `FREDD_ENABLED=false` keeps the container running without opening the SDR; it still sends stats
  (`"enabled":false`) and keeps the healthcheck green. The hub shows such a decoder as "disabled" and exports
  `fredhub_decoder_enabled`.
- **Setting:** fredd: `FREDD_NAME` labels a fredd (its dongle's role) in every message; the hub's decoder names include
  it.
- fredd: a probe-only fredd (`FREDD_PROTOCOLS` empty, `FREDD_PROBE` set), e.g. for a DPU dongle; its centre
  defaults to 200 kHz below the first probe channel. `FREDD_PROTOCOLS=itc` stops with "not implemented yet".
- docker-compose.example.yml: one fredd service per RTL-SDR dongle (EOT, HOT/DPU, ITC placeholder), the
  single-Airspy setup kept as a commented alternative.
- docs/positioning.md: train-position plan (Doppler along the track, PTC 220 MHz ITC radio, defect
  detectors, ATCS status) and a signal survey checklist.

## [0.6.1] - 2026-12-06

SoapyRemote streams start without a long wait.

### Fixed
- fredd: a SoapyRemote stream could stay without samples after start-up for minutes. fredd slept 5 ms
  after every empty read, so it fell behind the burst of empty packets the server sends while the device
  starts, and never caught up. Empty reads are now read again at once (for up to 100 ms per call).

## [0.6.0] - 2026-12-06

A new layout for the web pages, with a dashboard and a dark theme.

### Added
- **Setting:** Hub map backgrounds in light and dark: OpenStreetMap, Esri gray and CARTO (needs `FREDHUB_CARTO_KEY`,
  free from CARTO). `FREDHUB_MAP_TILES` (`osm`, `esri` or `carto`) sets the default: `carto` with a key, else `osm`. The
  hub does not start with `carto` and no key; each browser remembers its choice.
- **Update:** the CARTO key goes to every browser that opens the hub. Restrict it to the address of your hub in your
  CARTO account.

### Changed
- Hub: new layout with a sidebar: Dashboard, Trains, EOT decodes, HOT decodes, Passes, Units, Decoders.
  The dashboard shows summary tiles (decoders, units in range now, last train, totals), the map, and the
  last 24 hours of trains. EOT and HOT decodes have their own pages, with RF level, carrier offset and raw
  bits per frame, and HOT rows say whether the addressed EOT was heard. The Decoders page lists every
  figure each decoder reports, and the probe channels. `/map` now leads to the dashboard.
- Hub: light, dark or automatic theme (sidebar), remembered per browser; the map follows it.

### Fixed
- Hub: "unit passs" in the pager.
- fredd image build: the SoapySDR module check could fail at random (`grep -q` closing the pipe early, exit 141).

## [0.5.0] - 2026-12-06

Trains, train speed and a map.

### Added
- Hub: **Trains** page. A unit's passes less than `FREDHUB_TRAIN_GAP` (15 min) apart form one train, listed
  as a train (moving), a locomotive polling (HOT commands only, the EOT not heard) or an idle unit (not moving).
  Each train shows the transmitters heard under its address (the rear unit and, often, a second one with
  short bursts and a different carrier offset), and a detail page with carrier offset, RF level and
  brake-pipe pressure per burst. `/api/trains`, `/api/trains/{unit}/{start_ms}`.
- Hub: train speed from the Doppler shift of the rear unit as it passes, in `FREDHUB_SPEED_UNITS`
  (`mph,kmh` by default), shown only when the pass is clear.
- Hub: `FREDHUB_LAT` / `FREDHUB_LON` turn on a **Map** page (OpenStreetMap and OpenRailwayMap) and fetch the
  railway lines around the station from OpenStreetMap, cached in `railways.json` next to the database. The
  nearest main line gives the distance for the speed estimate unless `FREDHUB_TRACK_DISTANCE_M` is set.
  `FREDHUB_MAP=off` keeps the position local.
- fredd: frames from an SDR carry `rf_dbfs`, the RF level of the channel during the frame. Unlike `level_dbfs`
  (the FM audio level, nearly constant), it falls with distance.
- Hub: a notice on the live page when a decoder stops reporting.
- **Setting:** `FREDHUB_TRAIN_GAP`, `FREDHUB_SPEED_UNITS`, `FREDHUB_LAT`, `FREDHUB_LON`, `FREDHUB_MAP` and
  `FREDHUB_TRACK_DISTANCE_M` (see above). Also `FREDHUB_TRACKS_RADIUS_M` (default 25000), the radius in which the hub
  gets railway lines, and `FREDHUB_OVERPASS_URL`, the server that supplies them.
- Hub API: `/api/config` (settings of the hub, with the position) and `/api/tracks` (railway lines near the station).

### Changed
- Hub: a single frame that needed BCH correction from a unit not otherwise heard is no longer shown as a
  pass or unit until a second frame confirms it; such frames were mostly noise.
- **Update:** fredd: the recorder keeps the newest `FREDD_RECORD_MAX` files per channel and deletes older ones, instead
  of stopping at the limit. Files from earlier runs count too: move the recordings that you want to keep before the
  update.
- **Database:** new columns are filled from all stored messages at the first start, before the hub answers.

## [0.4.2] - 2026-12-05

fredd starts a silent SoapySDR stream again before it opens the device again.

### Changed
- fredd: a SoapySDR stream that returns only empty reads for 3 s is deactivated and activated again
  (up to 3 times) before fredd closes and reopens the device. SoapyAirspy ignores a failed
  `airspy_start_rx`, and the stream then delivers nothing at all; a second start usually works.
  A stream now counts as stalled after 15 s without samples (was 10 s).

## [0.4.1] - 2026-12-05

fredd recovers from a stalled SoapySDR stream without a restart.

### Changed
- fredd: when a SoapySDR stream stops delivering samples for 10 s, fredd closes it and reopens it itself
  after a back-off (5, 10, 20, then 30 s) instead of exiting. A quick close and reopen can leave a
  SoapyRemote server serving no samples for a while.
- fredd logs how long a SoapySDR stream took to deliver its first samples, and on a stall what
  readStream returned (timeouts, empty reads, overflows, error codes).

### Fixed
- fredd: an empty `FREDD_PROBE` (e.g. `PROBE=` in a compose `.env`) means no probe channels instead of an error.
- fredd container: the restart back-off after an error no longer exceeds s6's 5 s limit for finish
  scripts (which logged "finish script lifetime reached maximum value").

## [0.4.0] - 2026-12-05

fredd can examine extra channels, and strong neighbor channels no longer block EOT frames.

### Added
- **Setting:** fredd `--probe FREQ,...` (`FREDD_PROBE`): survey extra channels, e.g. `457925000,452925000` for
  distributed power (DPU). Anything with EOT or HOT framing there (also with mark and space swapped) is sent as a
  `"type":"probe"` message. A probe close to an existing channel shares its first stage, so it costs little CPU.
- **Setting:** fredd `--record-channels` (`FREDD_RECORD_CHANNELS`): record only some channels, e.g. `probe`.
- Every frame from an IQ input carries `freq_offset_hz`, the measured carrier offset (frequency error plus
  Doppler shift), for a later train speed estimate. The hub stores it.
- Hub: probe frames are stored apart from passes, listed at `/api/probe` and in a "Probe channels" section
  of the live page (shown only when probes are in use), counted in `/api/stats` and `/metrics`.

### Fixed
- The IQ channel filter passed ±15 kHz, so a signal on the neighbouring 12.5 kHz channel (DPU at 457.9250
  next to EOT at 457.9375) reached the decoder and could block EOT frames. It now passes ±6 kHz and stops
  a 10 dB stronger neighbour.

## [0.3.0] - 2026-12-05

EOT units and HOT commands have separate sections on the live page.

### Changed
- Hub: the live page has separate "Recent EOT units" and "Recent HOT commands" sections, 10 unit passes
  per page each with its own pager. Each section has columns for its own protocol: EOT shows brake
  pipe, motion, marker, battery and arm status; HOT shows the unit addressed, command, frame and
  transmission counts and parity. The station/SDR name is no longer shown in these sections.
- **Breaking:** `/api/bursts` takes `kind=eot|hot` (default `eot`) and returns 10 groups per page by default, not 20.
  Before, it gave EOT and HOT together: use `kind=hot` to get the HOT commands.

## [0.2.1] - 2026-12-05

The battery charge shows only when the unit reports it.

### Changed
- Hub: the battery column shows the charge level only when the unit reports one. Units that send 0
  (no level reported) show just the condition, e.g. "ok", instead of a misleading "ok · 0%".

## [0.2.0] - 2026-12-05

fredd also decodes HOT, the messages from the head of the train.

### Added
- HOT (head-of-train, 452.9375 MHz) decoding: unit address and command (status request, emergency).
- fredd `--protocols eot,hot`: one SDR capture feeds an EOT and a HOT channel (e.g. Airspy Mini at 6 MS/s).
- fredd `--record-dir`: saves the audio of every transmission heard on a channel as a WAV file.
- Hub: HOT commands shown with the unit's pass; HOT counts in tiles, passes and metrics.
- Hub: the live page groups each unit's pass into one row, expandable to its radio bursts and their frames,
  20 units per page.
- Hub: version shown in the header.
- **Setting:** `FREDD_PROTOCOLS` (default `eot`), `FREDD_HOT_FREQ` (452937500), `FREDD_HOT_MAX_BCH_ERRORS` (3),
  `FREDD_RECORD_DIR` (off), `FREDD_RECORD_THRESHOLD` (10 dB over the noise) and `FREDD_RECORD_MAX` (200 files for each
  channel, then the recording stops).
- Hub API: `/api/bursts` gives the latest passes with their frames, in pages.

### Changed
- Power and signal levels are shown with at most 3 decimals; long uptimes read as days and hours.
- The compose example builds the images itself (`docker compose up -d --build`).
- **Breaking:** Hub metrics: `fredhub_frames` has the label `type` (`eot` or `hot`), and the name of a decoder ends with
  its channel. Change queries that use them.

## [0.1.0] - 2026-12-05

The first version: an EOT decoder and a web hub.

### Added
- fredd: EOT decoder (1200 baud FFSK, BCH(63,45) error correction) with RTL-SDR, rtl_tcp, SoapySDR
  (including SoapyRemote and Airspy), rtlsdr-airband UDP audio, WAV and raw audio inputs; JSON output to
  stdout, UDP and TCP; decoder statistics.
- fredhub: web hub with live feed, train passes, unit history, brake-pressure graphs, JSON API and
  Prometheus metrics, stored in SQLite.
- Multi-arch Docker images (amd64, arm64) with healthchecks.

[Unreleased]: https://github.com/jschmall/fredhub/compare/v0.44.0...HEAD
[0.44.0]: https://github.com/jschmall/fredhub/compare/v0.43.0...v0.44.0
[0.43.0]: https://github.com/jschmall/fredhub/compare/v0.42.0...v0.43.0
[0.42.0]: https://github.com/jschmall/fredhub/compare/v0.41.0...v0.42.0
[0.41.0]: https://github.com/jschmall/fredhub/compare/v0.40.0...v0.41.0
[0.40.0]: https://github.com/jschmall/fredhub/compare/v0.39.0...v0.40.0
[0.39.0]: https://github.com/jschmall/fredhub/compare/v0.38.1...v0.39.0
[0.38.1]: https://github.com/jschmall/fredhub/compare/v0.38.0...v0.38.1
[0.38.0]: https://github.com/jschmall/fredhub/compare/v0.37.0...v0.38.0
[0.37.0]: https://github.com/jschmall/fredhub/compare/v0.36.0...v0.37.0
[0.36.0]: https://github.com/jschmall/fredhub/compare/v0.35.0...v0.36.0
[0.35.0]: https://github.com/jschmall/fredhub/compare/v0.34.0...v0.35.0
[0.34.0]: https://github.com/jschmall/fredhub/compare/v0.33.0...v0.34.0
[0.33.0]: https://github.com/jschmall/fredhub/compare/v0.32.0...v0.33.0
[0.32.0]: https://github.com/jschmall/fredhub/compare/v0.31.0...v0.32.0
[0.31.0]: https://github.com/jschmall/fredhub/compare/v0.30.0...v0.31.0
[0.30.0]: https://github.com/jschmall/fredhub/compare/v0.29.0...v0.30.0
[0.29.0]: https://github.com/jschmall/fredhub/compare/v0.28.0...v0.29.0
[0.28.0]: https://github.com/jschmall/fredhub/compare/v0.27.0...v0.28.0
[0.27.0]: https://github.com/jschmall/fredhub/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/jschmall/fredhub/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/jschmall/fredhub/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/jschmall/fredhub/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/jschmall/fredhub/compare/v0.22.1...v0.23.0
[0.22.1]: https://github.com/jschmall/fredhub/compare/v0.22.0...v0.22.1
[0.22.0]: https://github.com/jschmall/fredhub/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/jschmall/fredhub/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/jschmall/fredhub/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/jschmall/fredhub/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/jschmall/fredhub/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/jschmall/fredhub/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/jschmall/fredhub/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/jschmall/fredhub/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/jschmall/fredhub/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/jschmall/fredhub/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/jschmall/fredhub/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/jschmall/fredhub/compare/v0.10.3...v0.11.0
[0.10.3]: https://github.com/jschmall/fredhub/compare/v0.10.2...v0.10.3
[0.10.2]: https://github.com/jschmall/fredhub/compare/v0.10.1...v0.10.2
[0.10.1]: https://github.com/jschmall/fredhub/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/jschmall/fredhub/compare/v0.9.2...v0.10.0
[0.9.2]: https://github.com/jschmall/fredhub/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/jschmall/fredhub/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/jschmall/fredhub/compare/v0.8.1...v0.9.0
[0.8.1]: https://github.com/jschmall/fredhub/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/jschmall/fredhub/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/jschmall/fredhub/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/jschmall/fredhub/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/jschmall/fredhub/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/jschmall/fredhub/compare/v0.4.2...v0.5.0
[0.4.2]: https://github.com/jschmall/fredhub/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/jschmall/fredhub/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/jschmall/fredhub/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/jschmall/fredhub/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/jschmall/fredhub/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/jschmall/fredhub/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/jschmall/fredhub/releases/tag/v0.1.0
