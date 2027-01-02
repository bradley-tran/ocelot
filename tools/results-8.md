Iteration 8 on 2027-01-02: PDFs and two more terminals. The 40 sites were not surveyed, because nothing has changed about loading
pages.

## What each terminal shows

Before → after. Checked with pictures of Kitty 0.51, Ghostty 1.4 and Rio 0.6 on a screen that nobody sees.

| | Kitty | Ghostty | Rio |
|---|---|---|---|
| Pictures and icons | sharp → sharp | blocks → sharp | blocks → sharp |
| PDFs | as printed → as printed | text → as printed | text → as printed |
| Pictures behind texts | sharp → sharp | blocks → sharp | blocks → blocks around the letters |
| GIFs | move → move | still → move | still → still |
| Videos | on the page → on the page | in a window → on the page | in a window → on the page |
| Large titles | yes → yes | no → no | no → no |

## PDFs

| | Before | After |
|---|---|---|
| Passwords | could only be saved | asked for |
| Table of contents | no | `p` |
| Zoom | no | 50% to 400% |
| Notes of others | only their signs | `P`, a click or `f` |
| Forms | only to look at | can be filled in and saved as a copy |

Milliseconds until everything on screen is sharp, in a terminal with 1600×900 pixels. Middle of 5 rounds with both builds in turns
(`papers.py`):

| File | First screen | Next screen | To 150% | Back to 100% |
|---|---|---|---|---|
| Paper with 15 pages | 225 → 221 | 37 → 32 | 87 | 70 |
| Scan | 234 → 221 | 48 → 37 | 109 | 97 |
| Japanese, 337 pages | 261 → 250 | 16 → 18 | 126 | 66 |
| Manual, 3120 pages | 582 → 496 | 22 → 22 | 352 | 185 |

The aim for zooming was 150 ms. Files with thousands of pages miss it. The numbers in `survey-7.md` are higher because they were
measured in another way.

| Form | First screen | Until new text in a field is there |
|---|---|---|
| W-9, 23 fields | 222 | 85 |
| 1040, 207 fields | 250 | 92 |

The aim for new text was 200 ms. A screen with 3834×2000 pixels takes about 260 ms, half of it for sending the picture.

## Filled in forms in other programs

25 forms with Vietnamese text in all text fields: four of the IRS and USCIS, 13 from the tests of pdf.js, and eight small ones made with
LibreOffice and LaTeX, four of them with different kinds of encryption.

- The bytes of the original are unchanged at the start of every copy.
- `pypdf` reads all values, also in the encrypted files. `pdftotext` finds the texts that fit into their fields.
- Poppler draws them without errors, and `qpdf`'s check finds nothing that the originals do not have too.
- Chromium was checked with three of them: LaTeX, W-9 and AES-256.
