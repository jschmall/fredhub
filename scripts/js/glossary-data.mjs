// Terms that are only in the documentation, the API, or the technical pages. scripts/js/build-glossary.mjs
// puts them in docs/glossary.html after the words of the web pages (crates/hub/static/js/words.js).
// The language is ASD-STE100, as in words.js. js-tests/glossary.test.mjs does a check of the text.

/** How the hub makes one train record from the radio messages. */
export const STEPS = [
  ["The signals show where the front is.", "When a train passes a signal site, the signal behind its front changes to Stop. fredhub hears the report of the site."],
  ["The signals show where the rear is.", "When the last car leaves that part of the track, the signal changes back. The time between the two changes and the speed give the length."],
  ["Two signal sites give the speed and the direction.", "fredhub divides the distance between the sites by the time between them. The order of the sites gives the direction."],
  ["The rear device adds data.", "It sends the brake air pressure and tells if the last car moves. Its frequency changes when it passes, and that gives a second estimate of the speed."],
  ["The locomotive radios add numbers.", "Locomotives send messages to the radio towers. fredhub learns their numbers and the towers that they use."],
  ["fredhub puts the parts together.", "It uses the time and the place of each part. When it is not sure, the page shows \"likely\" or \"possible\"."],
];

/** The four receivers: frequency and more text. */
export const RECEIVER_MORE = {
  eot: ["457.9375 MHz", "A radio box on the last car, with a red light that flashes. Railroads call it a FRED (flashing rear-end device)."],
  hot: ["452.9375 MHz", "The radio box in the lead locomotive. It asks the rear device for its status. It can also send an emergency brake command."],
  dpu: ["452 MHz and 457 MHz", "The radio between the lead locomotive and locomotives farther back in the train. The lead locomotive sends commands, and the others send their status."],
  itc: ["220 MHz", "The radio network of the railroad safety system (PTC). fredhub hears signal sites, locomotives, and radio towers on it."],
};

/** Parts of the pages that are not a term: [text on the page, where, what it means]. */
export const PAGE_TEXTS = [
  ["Nearest Line", "Live, title", "The distance from the receiver to the nearest main line on the map. Without a main line, it is the distance to the nearest track."],
  ["Trains now", "Live", "The trains that fredhub hears now. The list changes automatically."],
  ["Not shown", "Live", "Trains that fredhub hears but does not show, because they are far away or do not move."],
  ["First heard", "Live, Trains", "The time of the first message. The page shows it when the time at the receiver is not known."],
  ["Locomotives, train unknown", "Live", "Locomotives that fredhub hears but cannot match to a train."],
  ["Earlier today", "Live", "The trains that passed today."],
  ["Reverse", "Live, track diagram", "This button exchanges the two ends of the track diagram."],
  ["Map off", "All pages except Playback", "The map operates only when the EOT, HOT, and ITC receivers send reports. Without one of them, the pages show tables."],
  ["Show technical columns", "Trains", "This button adds the columns with brake air pressure, device numbers, and power."],
  ["Technical details", "Live, Train details, Equipment", "Select this text to see the values for experts."],
  ["Not reliable", "Trains, Train details", "The estimate of the length is not in the usual limits, so fredhub does not show it."],
  ["Never heard", "Equipment", "Locomotives in the imported list that fredhub has not heard."],
  ["Main route, Other route", "Signals", "The position of a switch: normal or reverse."],
  ["Mile 238.9", "Live, Signals", "A signal site without a name. Import files call these sites \"intermediate\". The mile marker identifies the site."],
  ["Changed in the last 10 minutes", "Signals", "This filter shows only the sites with a new signal state."],
  ["452 MHz, 457 MHz", "Receivers", "The two frequency bands of the remote locomotives. One receiver can be off while the other one is on."],
  ["Inverted", "Receivers, Message log", "The two tones of the signal are exchanged. This occurs on some test channels."],
];

/** Terms of the documentation and of the technical data: topic title -> [term, what it means]. */
export const DOC_TERMS = {
  "Railroad terms": [
    ["Block", "A part of the track between two signals. The signal at its start shows Stop while a train is in the block."],
    ["Control point", "A signal site with a name and usually with a switch. The railroad controls it from a distance."],
    ["Code table", "The list of the meanings of the signal codes. Each railroad has its own codes. The table in fredhub is an estimate from train movements."],
    ["Reporting mark", "The initials of a railroad, for example UP. XR is an example mark in the documentation."],
    ["Train symbol", "The name that a railroad gives to a train service. It is not on the radio, so fredhub cannot show it."],
    ["Locotrol", "The product name of the usual radio system for remote locomotives."],
    ["Independent brake", "The brake for the locomotives only."],
    ["Bail-off", "A release of the locomotive brakes while the train brake stays on. The code for it is not proven."],
    ["Reverser", "The control that selects the direction of a locomotive: forward, center, or reverse."],
    ["Tractive effort", "The force with which a locomotive pulls. The unit in the message is not proven."],
    ["psi, psig", "Pounds per square inch, a unit of air pressure. psig is relative to the air around the train."],
  ],
  "Train-control radio": [
    ["PTC (Positive Train Control)", "A safety system in the United States. It can stop a train automatically to prevent a collision or too much speed."],
    ["ITC (Interoperable Train Control)", "The 220 MHz radio network that PTC uses. The equipment of different railroads can use the same network."],
    ["WIU (Wayside Interface Unit)", "The unit at a signal site that sends the states of the signals and the switches."],
    ["HR, FR", "Half rate (16 kbit/s) and full rate (32 kbit/s): the two data speeds of the ITC radio."],
    ["Channel number", "The channels are 25 kHz apart. The frequency of channel n is 217.5875 MHz + n × 25 kHz."],
    ["HMAC", "A code at the end of a signal report that proves its source. fredhub does not do a check of it."],
    ["TTL", "Time to live: a counter in the header of a signal report."],
    ["ATCS", "An older railroad radio system at 896 MHz and 935 MHz. fredhub does not receive it."],
  ],
  "Radio terms": [
    ["SDR (software-defined radio)", "A radio receiver that uses software to select and decode signals."],
    ["RTL-SDR, Airspy, HydraSDR", "SDR products that fredhub can use."],
    ["SoapySDR, rtl_tcp", "Two methods to connect an SDR to the decoder. rtl_tcp uses the network."],
    ["MS/s", "Millions of samples per second. A larger value receives a wider range of frequencies."],
    ["Gain", "The amplification of the SDR, in dB."],
    ["ppm, FREDD_PPM", "Parts per million: the frequency correction of an SDR. FREDD_PPM is its setting."],
    ["Center frequency", "The middle of the frequency range that the SDR receives."],
    ["dB, dBFS", "Units of signal level. dBFS is relative to the strongest signal that the receiver can measure."],
    ["Carrier", "The radio wave of a transmitter. A transmitter can send a carrier without data."],
    ["Gate", "A function of the ITC receiver. It decodes a channel only when a signal is there."],
    ["Doppler effect", "The change of a frequency when the transmitter moves. For a rear device, it is about 3 Hz for each mph."],
    ["RF peak", "The time when the signal of the rear device was strongest. fredhub uses it when the Doppler data is not sufficient."],
    ["AFSK, FFSK", "Data as two audio tones. EOT and HOT use 1200 Hz and 1800 Hz. DPU uses 1300 Hz and 2100 Hz."],
    ["π/4-DQPSK", "The modulation of the ITC radio."],
    ["Baud", "Symbols per second. EOT, HOT, and DPU use 1200 baud."],
    ["IQ, SigMF, WAV", "File formats for radio recordings."],
  ],
  "Software and data terms": [
    ["fredhub, hub", "The web server. It keeps the data and supplies the pages."],
    ["fredd", "The decoder program. It changes radio signals to messages and sends them to the hub."],
    ["Frame", "The technical word for one EOT or HOT message."],
    ["Packet", "The technical word for one ITC message."],
    ["Pass", "A time when fredhub heard one rear device. 2 minutes without a message end a pass."],
    ["Train model", "The part of the hub that puts all messages together as train records."],
    ["BCH, Reed-Solomon (RS)", "Codes that find and correct errors. EOT and HOT use BCH, and ITC uses Reed-Solomon."],
    ["CRC, LRC, parity", "Codes that find errors in a message. They cannot correct them."],
    ["Hex, 0x55", "Numbers with base 16. The technical pages use them for codes and data."],
    ["API, JSON", "The data interface of the hub, and its text format."],
    ["WebSocket", "A connection that lets the hub send new data to an open page."],
    ["Ingest, bearer token", "A method for a different program to send data to the hub. A secret token protects it."],
    ["UDP, TCP", "Network protocols. fredd sends its messages to the hub by UDP."],
    ["Retention", "The time that the hub keeps data. The settings give the number of days for ITC data."],
    ["Environment variable", "A setting of a program, for example FREDHUB_TIMEZONE. The document configuration.md has the full list."],
    ["SQLite", "The database of the hub. It is one file."],
    ["Docker, container, compose", "The tools that install and start the programs."],
    ["OpenStreetMap, Overpass", "The source of the rail lines on the map, and its query service."],
  ],
};

/** The message types of the ITC radio: code -> what it is. The names come from the web page. */
export const CODES = {
  0x01: "Probably the state of the message queue of a tower. This meaning is not proven.",
  0x02: "A tower sends its ID, its position, its channel, and its traffic level about every 18 seconds.",
  0x03: "A radio tells that it received a message.",
  0x04: "Probably a radio that asks a tower for a channel. This meaning is not proven.",
  0x05: "Control data between the towers and the radios. This is the most frequent type.",
  0x06: "The UTC time.",
  0x07: "The time offset and the sequence number of a tower.",
  0x33: "The state of the signals and the switches of one site, at half rate.",
  0x34: "The same report at full rate.",
  0x70: "A message from one radio to one other radio. Some of these messages have a locomotive number.",
};

/** The fields of /api/stats: [field, what it counts]. */
export const STATS = [
  ["version, started_ms", "The version of the hub, and the time when it started."],
  ["received", "All inputs that the hub accepted after it started."],
  ["rejected", "Inputs that the hub could not read."],
  ["totals.frames", "EOT messages in the database."],
  ["totals.hot_frames", "HOT messages in the database."],
  ["totals.dpu_messages", "DPU messages in the database."],
  ["totals.probe_frames", "Messages from test channels in the database."],
  ["totals.passes", "Passes of rear devices."],
  ["totals.units", "Different rear devices."],
  ["totals.last_frame_ms", "The time of the newest EOT or HOT message."],
  ["itc_packets", "ITC messages in the database, in total and for each type. The hub deletes old messages."],
  ["live_messages", "Updates that the hub sent to open pages, for each kind."],
  ["train_model.full_…", "The full calculation of the train records of the last day: the number of runs and their time."],
  ["train_model.fast_…", "The quick calculation of the trains that are active now: the number of runs and their time."],
  ["train_model.refreshes", "The number of times that the hub calculated the list of active trains."],
];
