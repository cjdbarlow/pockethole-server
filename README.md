<img src="pockethole.jpg" alt="Pockethole logo" align="right" width="160">

# Pockethole Server

[![Pockethole Build Status](https://github.com/cjdbarlow/pockethole-server/actions/workflows/ci.yml/badge.svg)](https://github.com/cjdbarlow/pockethole-server/actions/workflows/ci.yml)

Pockethole is a lightweight synchronisation tool designed for synchronising a single folder of a large number of small files between a handful of devices.

Pockethole aspires to be lightweight, fast, and robust, with intelligent merge-conflict handling for a variety of common text file formats. It's lightweight and fast; the rest has yet to be determined.

## Features

* Mostly works

## How to

### Server commands

|    Command     |                                   What it does                                  |
| -------------- | ------------------------------------------------------------------------------- |
| `start`        | Start the server                                                                |
| `pair NAME`    | Make a one-time code to pair a device NAME                                      |
| `devices`      | List all paired devices, showing when each was paired and when it was last seen |
| `unpair NAME`  | Remove a device NAME                                                            |
| `unpair --all` | Remove every device after confirmation                                          |
| `sweep`        | Remove unreferenced attachments                                                 |
| `help`         | Show the list of commands                                                       |
| (none)         | Shows help                                                                      |

### Server Settings

Settings are environment variables, read when the program starts. For example:

```sh
POCKETHOLE_LISTEN=0.0.0.0:9090 pockethole-server start
```

|                Setting                 |     Default      |                                     Function                                     |
| -------------------------------------- | ---------------- | -------------------------------------------------------------------------------- |
| `POCKETHOLE_LISTEN`                    | `127.0.0.1:9090` | (Address) and Port the server listens on                                         |
| `POCKETHOLE_DATA`                      | `data`           | Folder holding the database (`pockethole.db`) and `attachments/`                 |
| `POCKETHOLE_MAX_UPLOAD_MB`             | `20`             | Largest size of text or binary file, in megabytes (at least 2)                   |
| `POCKETHOLE_PAIR_LIMIT_MINUTES`        | `30`             | How long a pairing code stays valid (5 to 255)                                   |
| `POCKETHOLE_PAIR_LIMIT_COUNT`          | `50`             | Wrong pairing guesses before every outstanding code is cancelled (10 to 255)     |
| `POCKETHOLE_AUTO_SWEEP_INTERVAL_HOURS` | `168`            | How often the server sweeps unreferenced attachments. Disabled if set to 0       |
| `POCKETHOLE_SWEEP_AGE_HOURS`           | `24`             | How old in hours an unreferenced attachment must be before a sweep can remove it |

## Roadmap

* Docker image
* File name-rules
* Push synchronisation (wake-up)
* Gzip compression for transfer
* Conflict log
* Intelligent merge-conflict handling
    * Markdown
    * Org
    * Quarto
* Mass-delete guard
* File history command
* Restore old version command
* Backup database
* Export files
* Trim history

***

## Licence

Pockethole Server is free software under the [GNU General Public License, version 3](LICENSE).
