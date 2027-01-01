Share of the words that are visible in Chromium (1280 px wide) that Ocelot shows too, before and after iteration 7, in one
round on 2027-01-02. The times are only rough, because several sites were loading at once.

| Site | Words | Without scripts, % | With scripts, % | Time with scripts, s |
|---|---|---|---|---|
| guardian | 1181 | 100 → 100 | 100 → 100 | 1.9 → 2.0 |
| spiegel | 1695 | 58 → 58 | 99 → 99 | 4.3 → 3.8 |
| lemonde | 899 | 87 → 87 | 87 → 87 | 2.8 → 2.9 |
| mdn | 540 | 93 → 93 | 98 → 98 | 5.0 → 4.1 |
| python | 922 | 100 → 100 | 100 → 100 | 1.0 → 0.7 |
| rustbook | 895 | 84 → 84 | 100 → 100 | 1.5 → 2.0 |
| docsrs | 685 | 99 → 99 | 100 → 100 | 0.8 → 0.9 |
| react | 443 | 100 → 100 | 100 → 100 | 2.3 → 2.2 |
| k8s | 575 | 98 → 98 | 100 → 100 | 1.3 → 1.3 |
| mslearn | 164 | 67 → 67 | 100 → 100 | 3.2 → 2.5 |
| hn | 284 | 100 → 100 | 100 → 100 | 1.2 → 1.2 |
| lobsters | 225 | 98 → 98 | 100 → 100 | 2.0 → 2.0 |
| discourse | 276 | 86 → 86 | 99 → 99 | 7.5 → 7.2 |
| bsky | 73 | 0 → 0 | 100 → 100 | 10.6 → 7.1 |
| github | 359 | 62 → 62 | 94 → 94 | 6.7 → 2.6 |
| gitlab | 148 | 23 → 23 | 86 → 86 | 4.1 → 4.0 |
| codeberg | 547 | 87 → 87 | 89 → 89 | 2.4 → 2.5 |
| pypi | 1 | 0 → 100 | 100 → 100 | 1.7 → 2.0 |
| amazon | 118 | 2 → 2 | 8 → 8 | 1.8 → 2.8 |
| ikea | 456 | 86 → 86 | 74 → 96 | 2.7 → 6.9 |
| wikipedia | 1066 | 99 → 99 | 100 → 100 | 1.2 → 1.2 |
| arxiv | 231 | 100 → 100 | 100 → 100 | 1.1 → 1.1 |
| osm | 56 | 36 → 36 | 98 → 98 | 1.3 → 1.5 |
| rustplay | 10 | 0 → 0 | 100 → 100 | 1.2 → 2.3 |
| regex101 | 143 | 81 → 81 | 93 → 93 | 3.0 → 10.2 |
| youtube | 102 | 0 → 0 | 79 → 49 | 6.5 → 10.2 |
| excalidraw | 47 | 0 → 0 | 79 → 79 | 2.3 → 1.6 |
| aljazeera | 419 | 79 → 78 | 95 → 95 | 5.1 → 2.6 |
| dw | 557 | 88 → 88 | 96 → 96 | 4.6 → 4.5 |
| tildes | 665 | 100 → 100 | 100 → 100 | 4.4 → 4.4 |
| packagist | 159 | 98 → 98 | 100 → 100 | 1.8 → 1.8 |
| rubygems | 129 | 99 → 99 | 100 → 100 | 0.7 → 0.7 |
| thomann | 298 | 81 → 81 | 97 → 94 | 3.5 → 3.4 |
| mcwiki | 1411 | 99 → 99 | 100 → 100 | 3.1 → 3.6 |
| gentoo | 1496 | 100 → 100 | 100 → 100 | 25.0 → 25.0 |
| jsfiddle | 93 | 5 → 5 | 47 → 47 | 1.9 → 1.5 |
| adafruit | 91 | 91 → 91 | 91 → 91 | 1.2 → 2.0 |
| xfceforum | 152 | 98 → 98 | 98 → 98 | 1.8 → 1.7 |
| tagesschau | 684 | 95 → 95 | 100 → 100 | 5.9 → 11.0 |
| nasa | 284 | 100 → 100 | 100 → 100 | 2.7 → 2.8 |

- IKEA shows its products now (27 lines with prices instead of one). They need an answer from a hidden login.
- YouTube suggests something else each time. Two looks with Chromium only have 35 to 60% of their words in common. The old
  build has the message that the browser cannot play the video, which was wrong.
- PyPI sent Chromium a question for robots in this round. In the one before it was 91 → 91. Amazon sends all three hardly
  more than an empty page.
- Thomann had 97 → 97 and 95 → 97 in other rounds.
- The Gentoo page did not end within 25 s with either build. In the round before it took 3.5 and 9.2 s.

How long people wait after a click, by `clicks.py` with six turns for each program, in milliseconds. "First" is when something
changes on the screen, and "full" when all new words are there. The cards are pages from `pages.py`.

| Page | First | Full |
|---|---|---|
| 5 cards | 4 → 3 | 4 → 3 |
| 500 cards | 36 → 10 | 36 → 10 |
| 500 cards and a box | 44 → 16 | 44 → 16 |
| 3000 cards | 218 → 58 | 218 → 58 |
| 3000 cards and a box | 273 → 94 | 273 → 94 |
| bsky | 207 → 130 | 439 → 234 |
| mdn | 2 → 3 | 118 → 66 |
| youtube | 2 → 2 | 365 → 302 |
| regex101 | 130 → 117 | 318 → 296 |
| github | 38 → 34 | 40 → 37 |
| react | 1069 → 1007 | 1076 → 1010 |
| discourse | 2 → 2 | 1887 → 2002 |

Differences as small as those of the last five sites are within the noise. They wait for their own scripts and servers.

How long people wait in the viewer, by `speed.py` with four to six turns for each program, in seconds, with scripts:

| Site | First | Full |
|---|---|---|
| guardian | 0.43 → 0.38 | 0.44 → 0.39 |
| spiegel | 1.29 → 1.62 | 1.29 → 1.62 |
| wikipedia | 0.44 → 0.47 | 0.44 → 0.48 |
| github | 0.42 → 0.34 | 1.49 → 1.48 |
| mdn | 0.35 → 0.29 | 1.61 → 1.55 |
| discourse | 4.23 → 4.24 | 4.23 → 4.25 |
| bsky | 2.58 → 2.67 | 5.07 → 4.81 |
| youtube | 1.93 → 3.25 | 3.36 → 3.79 |
| react | 0.38 → 0.32 | 0.39 → 0.32 |
| mslearn | 0.32 → 0.32 | 0.68 → 0.65 |
| pypi | 0.53 → 0.29 | 0.53 → 0.30 |
| amazon | 0.35 → 0.31 | 0.35 → 0.31 |

Spiegel takes between 1 and 2.4 s each time, with both builds. The first text of YouTube was the wrong message about the video.

PDFs in a terminal with 1600×900 pixels, from the start of Ocelot until the whole first screen is sharp, and then for each
further screen:

| File | First screen | Next screen |
|---|---|---|
| Paper with 15 pages | 292 ms | 106 ms |
| Scan | 316 ms | 129 ms |
| Japanese, 337 pages | 329 ms | 100 ms |
| Manual, 3120 pages | 633 ms | 98 ms |

The words of nine files are the same as those of `pdftotext`, except for 0 to 1.2% that are mostly split in other places.
