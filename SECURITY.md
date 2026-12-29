# Security

## Which versions get fixes

Renegade is in early development, and only the newest release gets fixes.

| Version | Fixes |
| --- | --- |
| Newest release and `main` | Yes |
| Everything older | No |

## Reporting a problem

Please do **not** open a public issue for something that could harm people.

1. Go to the [Security tab](https://github.com/TS-DEV-DEBUG-V2/Renegade/security) and choose **Report a vulnerability**.
2. If that button is not there, open an issue that only asks for a private way to talk, without any details.

Useful in a report:

- the version of Renegade and of Windows
- what an attacker could do
- steps or a small file of your own that show it. Never attach games, keys or firmware
- whether others know about it already

This is a hobby project of very few people, so there are no promised times. Reports are read, answered, and fixed as soon as
possible. You are named in the release notes if you like. Please give us time for a fix before you publish.

## What counts

- A program or file that gets out of the emulator: running code on the host, or reading and writing files outside of the SD
  card and save folders
- Network access although it is switched off, or connections from outside with `local`
- Memory errors that a crafted NRO, NSP, XCI, NCA, texture or shader can cause
- Problems in the libraries that Renegade contains, if they matter here

Not security problems: a game that crashes, wrong pictures, bad speed, or harm that a program does to its own SD card folder.

## Staying safe

- Renegade runs guest code as native code in its own process. It keeps guest programs away from your files, but it is **not a
  hardened sandbox**. Only run programs that you trust.
- Leave the network off for programs that do not need it. `open` lets others on your network connect to guest programs.
- Download Renegade only from [its releases](https://github.com/TS-DEV-DEBUG-V2/Renegade/releases), and compare the SHA-256
  that is given there.
