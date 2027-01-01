Share of the words that are visible in Chromium (1280 px wide) that Ocelot shows too, before and after iteration 6, in one
round on 2027-01-01. The times are only rough, because several sites were loading at once. What YouTube suggests is different each
time.

| Site | Words | Without scripts, % | With scripts, % | Time with scripts, s |
|---|---|---|---|---|
| guardian | 1173 | 95 → 95 | 95 → 95 | 2.0 → 2.2 |
| spiegel | 1748 | 60 → 60 | 99 → 99 | 7.7 → 5.6 |
| lemonde | 960 | 91 → 91 | 87 → 91 | 3.4 → 2.7 |
| mdn | 540 | 93 → 93 | 98 → 98 | 9.6 → 8.3 |
| python | 922 | 100 → 100 | 100 → 100 | 0.8 → 0.9 |
| rustbook | 895 | 84 → 84 | 100 → 100 | 1.3 → 2.0 |
| docsrs | 685 | 99 → 99 | 100 → 100 | 2.0 → 0.8 |
| react | 443 | 100 → 100 | 100 → 100 | 2.8 → 2.6 |
| k8s | 575 | 98 → 98 | 100 → 100 | 1.4 → 2.3 |
| mslearn | 164 | 67 → 67 | 100 → 100 | 3.8 → 1.7 |
| hn | 290 | 100 → 100 | 100 → 100 | 1.4 → 1.2 |
| lobsters | 223 | 99 → 99 | 100 → 100 | 2.1 → 2.0 |
| discourse | 264 | 85 → 85 | 99 → 100 | 10.6 → 8.8 |
| bsky | 473 | 0 → 0 | 99 → 99 | 9.5 → 11.2 |
| github | 356 | 62 → 62 | 94 → 94 | 3.8 → 3.8 |
| gitlab | 148 | 23 → 23 | 86 → 86 | 4.2 → 4.2 |
| codeberg | 548 | 87 → 87 | 89 → 89 | 3.3 → 2.5 |
| pypi | 317 | 89 → 89 | 91 → 91 | 1.6 → 2.4 |
| amazon | 114 | 2 → 2 | 93 → 93 | 6.7 → 5.7 |
| ikea | 456 | 86 → 86 | 74 → 74 | 3.0 → 2.8 |
| wikipedia | 1066 | 99 → 99 | 100 → 100 | 1.3 → 1.2 |
| arxiv | 231 | 100 → 100 | 100 → 100 | 1.2 → 1.2 |
| osm | 56 | 36 → 36 | 98 → 98 | 6.2 → 2.0 |
| rustplay | 10 | 0 → 0 | 100 → 100 | 1.1 → 3.7 |
| regex101 | 151 | 77 → 77 | 88 → 88 | 3.1 → 3.3 |
| youtube | 101 | 0 → 0 | 82 → 56 | 12.3 → 6.3 |
| excalidraw | 47 | 0 → 0 | 79 → 79 | 4.3 → 1.8 |
| aljazeera | 406 | 80 → 80 | 94 → 94 | 6.8 → 2.6 |
| dw | 572 | 89 → 89 | 98 → 98 | 4.1 → 4.3 |
| tildes | 643 | 100 → 100 | 100 → 100 | 6.0 → 4.9 |
| packagist | 160 | 98 → 98 | 100 → 100 | 2.4 → 3.3 |
| rubygems | 125 | 99 → 99 | 100 → 100 | 3.1 → 0.7 |
| thomann | 288 | 81 → 80 | 96 → 97 | 3.5 → 5.6 |
| mcwiki | 1411 | 99 → 99 | 100 → 100 | 3.5 → 4.5 |
| gentoo | 1496 | 100 → 100 | 100 → 100 | 4.2 → 3.5 |
| jsfiddle | 79 | 6 → 6 | 47 → 47 | 1.7 → 1.5 |
| adafruit | 93 | 89 → 89 | 89 → 89 | 1.6 → 1.8 |
| xfceforum | 155 | 97 → 97 | 97 → 97 | 1.8 → 1.6 |
| tagesschau | 601 | 94 → 94 | 100 → 100 | 9.3 → 7.6 |
| nasa | 280 | 100 → 100 | 100 → 100 | 3.5 → 2.7 |

How long people wait in the viewer, by `speed.py` with five turns for each program, in seconds. "First" is the first text of
the page, and "full" is nearly all of what is on the screen in the end.

| Site | First, with scripts | Full, with scripts | First, without scripts |
|---|---|---|---|
| guardian | 1.36 → 0.42 | 1.37 → 0.42 | 0.56 → 0.53 |
| spiegel | 2.50 → 1.25 | 2.50 → 1.92 | 2.29 → 2.00 |
| wikipedia | 0.50 → 0.46 | 0.51 → 0.47 | 0.78 → 0.55 |
| github | 1.04 → 0.36 | 1.48 → 1.40 | 0.34 → 0.34 |
| mdn | 1.42 → 0.37 | 2.74 → 1.91 | 0.47 → 0.41 |
| discourse | 4.97 → 4.44 | 4.97 → 4.44 | 1.81 → 1.93 |
| bsky | 2.76 → 2.52 | 5.03 → 4.87 | nothing |
| youtube | 2.48 → 2.07 | 3.70 → 3.61 | nothing |
| react | 1.69 → 0.43 | 1.69 → 0.44 | 0.66 → 0.46 |
| mslearn | 1.57 → 1.14 | 1.60 → 1.57 | 1.11 → 1.13 |
| pypi | 1.18 → 0.34 | 1.18 → 0.34 | 0.73 → 0.55 |
| amazon | 1.84 → 1.41 | 2.95 → 2.90 | 0.20 → 0.21 |

Videos, with a local page that has versions from 360p to 4K, until the first frame after `v`:

| Network | Before | After | Processor, % of a core |
|---|---|---|---|
| as fast as it gets | 513 ms | 117 ms | 179 → 31 |
| 30 Mbit/s, 50 ms away | not within 8 s | 407 ms | |

A clip moves 529 ms after the mouse has come to rest on it, and 464 ms if there was one before. 300 ms of that are on purpose.
