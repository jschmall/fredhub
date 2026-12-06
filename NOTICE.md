# Credits

fredhub is an independent implementation. No code from the projects below is included.

- **Eric Reuter, PyEOT** (GPL-3.0), https://github.com/ereuter/PyEOT and the DEF CON 26 talk
  documented the EOT frame layout, the BCH generator polynomial and the check-bit key that fredhub
  implements, and (in code since removed from that repository) the HOT frame sync, address and command
  positions and the BCH(63,30) generator polynomial. Its sample recording `demo3eot.wav` is used as a test fixture: it is downloaded by
  `fixtures/fetch.sh` and is not redistributed in this repository.
- **russinnes/EOTDecode**, https://github.com/russinnes/EOTDecode was used as a reference decoder
  (minimodem + Python) to cross-check results on the sample recording.
