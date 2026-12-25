---
layout: ../../layouts/Doc.astro
title: Variables
description: Reference of all {variable} tokens supported in templates, captions, renaming, export, and ingest.
---

Variables insert file, date, camera, exposure, and IPTC values wrapped in curly braces, such as `{date}` or `{camera}`. Hover a row and click the icon on the right to copy a variable.

## Where variables work

Metadata templates, captions, batch rename, export, and upload rename support all variables listed on this page. Names are case-insensitive, and most have short Photo Mechanic aliases such as `{fbas}` for `{filenamebase}`.

Ingest **Subfolder** and **Rename** use a smaller set of five variables (`{date}`, `{camera}`, `{card}`, `{seq}`, and `{filename}`), with `strftime` date formats only. They also support [slices](#part-of-a-value) and [Hot Codes](/docs/templates-and-codes#hot-codes). See [Ingest](/docs/ingest#subfolder-and-filename-variables).

When expanding a field or template, PhotoRig expands code replacements before variables, so a code replacement can output variables on the same pass. Unknown variables stay unchanged and appear below the field.

## Part of a value

`{variable:start,length}` keeps `length` characters of a value starting from position `0`. For example, `{fbas:0,3}` returns `DSC` for `DSC_0001`. If the slice runs past the end, it returns the remaining characters. `{date:FORMAT}` and `{seq:WIDTH}` keep their own formatting syntax; to slice a date, use `{shot:0,4}`.

## File and folder

<div data-copy-column="0">

| Variable | Aliases | Example output |
| --- | --- | --- |
| `{filename}` | `{file}` | `DSC_0001.NEF` |
| `{filenamebase}` | `{fbas}` | `DSC_0001` |
| `{folder}` | `{fldr}` | `day1` (parent folder name) |
| `{folderpath}` | `{fpth}` | `/photos/day1` |
| `{photofolder}` | | Parent folder name (`day1`) |
| `{path}` | | `/photos/day1/DSC_0001.NEF` |

</div>

## Date and time

Capture date variables read the photo's capture time, including any [capture time shift](/docs/file-operations-and-export#shift-capture-time). When a file has no capture time, PhotoRig falls back to the file modified time and then the current local time.

<div data-copy-column="0">

| Variable | Aliases | Example output |
| --- | --- | --- |
| `{date}` | `{shot}` | `2026-12-01` |
| `{date:FORMAT}` | | Custom format (see below) |
| `{time}` | | `19:08:09` |
| `{year4}` | `{yr4}` | `2026` |
| `{year2}` | `{yr2}` | `26` |
| `{month}` | `{mn}` | `5` |
| `{month0}` | `{mn0}` | `05` |
| `{day}` | | `6` |
| `{day0}` | | `06` |
| `{hour}` | | `7` (12-hour) |
| `{hour0}` | `{hr0}` | `07` (12-hour, zero-padded) |
| `{hour24}` | `{h24}` | `19` (24-hour, zero-padded) |
| `{minute}` | `{min}` | `08` |
| `{second}` | `{sec}` | `09` |
| `{subsecond}` | `{ssec}` | `250` (empty when zero) |
| `{ampm}` | | `AM` or `PM` |
| `{dow}` | | `Monday` |
| `{dow3}` | | `Mon` |
| `{monthname}` | `{mnn}` | `May` |
| `{monthname3}` | `{mnn3}` | `May` |
| `{monthnameap}` | `{mnap}` | `May.` |
| `{datesort}` | `{dats}` | `20261201` |
| `{datesortdash}` | `{dtsd}` | `2026-12-01` |
| `{timesort}` | `{tims}` | `190809` |
| `{timesortdash}` | `{tmsd}` | `19-08-09` |
| `{datemil}` | `{datm}` | `01DEC26` |
| `{now}` | | `2026-12-10 14:30:00` (current local time) |
| `{today}` | `{tday}` | `2026-12-10` (current local date) |
| `{iptcdate}` | `{idat}` | `20261201` (from IPTC Date created) |
| `{iptctime}` | `{itim}` | `190809` (from IPTC Date created) |

</div>

### Custom date formats

`{date:FORMAT}` accepts either `strftime` tokens (when the format contains `%`) or Photo Mechanic date tokens:

- `{date:%Y/%m/%d}` produces `2026/12/01`
- `{date:%Y%m%d_%H%M%S}` produces `20261201_190809`
- `{date:YYYY-MM-DD HH:mm}` produces `2026-12-01 19:08` (supports `YYYY`, `MM`, `DD`, `HH`, `mm`, and `ss`)

## Camera and exposure

<div data-copy-column="0">

| Variable | Aliases | Example output |
| --- | --- | --- |
| `{model}` | `{modl}`, `{camera}` | `NIKON Z 6` |
| `{serial}` | `{serialnum}`, `{snum}` | `6001234` |
| `{shutter}` | `{ss}` | `1/500` |
| `{aperture}` | `{f}` | `f/4` |
| `{iso}` | | `1600` |
| `{exposurecomp}` | `{comp}` | `-0.3` (empty when `0`) |
| `{focallength}` | `{lens}` | `35` |
| `{lenstype}` | `{lt}` | `NIKKOR Z 24-70mm f/2.8 S` |

</div>

Following Photo Mechanic's convention, `{lens}` expands to the focal length (`35`), while `{lenstype}` or `{lt}` expands to the lens model name.

## IPTC metadata fields

<div data-copy-column="0">

| Variable | Aliases | Field |
| --- | --- | --- |
| `{caption}` | `{capt}` | Caption |
| `{headline}` | `{head}` | Headline |
| `{keywords}` | `{keyw}` | Keywords (comma-separated) |
| `{byline}` | `{byln}`, `{name}`, `{photog}`, `{phtg}`, `{photographer}` | Byline |
| `{title}` | `{titl}` | Byline title |
| `{credit}` | `{cred}` | Credit |
| `{source}` | `{srce}` | Source |
| `{copyright}` | `{copy}` | Copyright |
| `{city}` | | City |
| `{state}` | `{stat}`, `{province}`, `{prov}` | State / province |
| `{country}` | `{cnty}` | Country |
| `{countrycode}` | `{ccod}` | Country code |
| `{location}` | `{loc}` | Location |
| `{event}` | `{evnt}` | Event |
| `{object}` | `{objt}`, `{slug}`, `{objectname}`, `{iptctitle}` | Object name |
| `{transref}` | `{tref}`, `{jobid}` | Job ID |
| `{instructions}` | `{inst}` | Instructions |
| `{captionwriter}` | `{cwrt}` | Caption writer |
| `{usageterms}` | | Rights usage terms |
| `{webstatement}` | | Web statement |
| `{digitalsourcetype}` | | Digital source type (its plain name) |
| `{creatoraddress}` | | Creator address |
| `{creatorcity}` | | Creator city |
| `{creatorregion}` | | Creator region |
| `{creatorpostalcode}` | | Creator postal code |
| `{creatorcountry}` | | Creator country |
| `{creatoremail}` | | Creator email |
| `{creatorphone}` | | Creator phone |
| `{creatorwebsite}` | | Creator website |
| `{alttext}` | | Alt text |
| `{extendeddescription}` | | Extended description |

</div>

## Sequence and whitespace

Sequence variables expand where a counter is active: ingest templates, batch rename, and upload rename.

<div data-copy-column="0">

| Variable | Aliases | Output |
| --- | --- | --- |
| `{seq}` | `{sequence}`, `{seqn}`, `{auto}` | Sequence number (`7`) |
| `{seq:WIDTH}` | | Zero-padded sequence number, width 1 to 20 (`{seq:4}` becomes `0007`) |
| `{nl}` | | Newline |
| `{tab}` | | Tab |

</div>
