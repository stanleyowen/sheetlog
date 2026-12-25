# Security

What Sheetlog protects against, how, and what it doesn't cover. Found a problem? Please [report it privately](https://github.com/stanleyowen/sheetlog/security/advisories/new) rather than in a public issue.

## Files are untrusted

Anyone may put a file in a shared folder, so Sheetlog expects some to be hostile.

- It only reads XML and compares it. It never runs macros or formulas, follows links, or decodes pictures and videos.
- Limits apply to what is really unpacked, not to what a file claims: 1 GB for Excel, 256 MB for Word and PowerPoint, 100,000 parts. Only 64 KB is unpacked when a save is noticed.
- Comparisons have limits on work and output, and can be cancelled. A crash while reading one file doesn't stop others from being kept.
- Links and pipes in watched folders are skipped, so they can't lead outside.
- Windows and macOS mark files from the internet, and Office is careful with those. The mark is stored with each version and put back when it is restored. If it isn't known, as for versions kept by 0.1.0 whose file has changed since, the copy is treated as untrusted.
- A comparison warns when macros were added or changed, whatever they are called inside the file, and when a file starts loading something from elsewhere, such as a remote template.

## The app

- The window can only call a fixed list of commands. It refers to files by number and has no access to the disk, the network or other programs.
- A version can only be restored next to a file whose timeline shows it. The current file is always kept first.
- History is stored in a folder that only your account can open.
- All of Sheetlog's own Rust code is compiled with `unsafe` forbidden.

## The Office panel

It is off until you connect it. See [how it works](office-panel.md).

- Messages are encrypted between the panel and the app with AES-256-GCM. Keys come from a 160-bit code and fresh random values for each connection. The server can't read, change or repeat them. If one is altered, left out or out of order, the connection ends and nothing after it is accepted. A request that arrives more than a minute late is refused.
- A panel only reaches files it opened by their path, and versions in their timelines. It can't list files, replace them, delete history or change settings.
- Paths from the panel never make Windows contact another computer, unless you have already connected it as a drive or added a folder from it to Sheetlog. Otherwise a path could be used to make Windows sign in to a stranger's server.
- At most 16 panels can be connected, and two comparisons run at a time.
- The add-in only has permission to read the open document.

## What isn't covered

- **History isn't separately encrypted.** Anyone who can use your account, or read an unencrypted disk, can read it. Turn on FileVault or BitLocker.
- **Whoever runs the panel's server controls the panel's code**, and could change it to read what the panel shows. So could Microsoft, whose script every add-in must load.
- **Recorded messages could be read later if the code leaks.** Disconnecting and connecting again gives a new code, which only protects messages from then on.
- **The server learns when things happen.** It sees addresses, times, message sizes, how many panels are open, and roughly when you save. It can also hold messages back or disconnect you.
- **The encryption hasn't been reviewed by an outside expert.** It has automatic tests against a hostile server and an AI-assisted review, which is not the same. Don't use the panel with sensitive files.
- **The installers aren't signed** with a paid certificate. Installers built after 0.1.0 come with checksums and a proof of origin: `gh attestation verify <file> --repo stanleyowen/sheetlog`.
- **There are no automatic updates.** Watch the repository's releases to hear about fixes.
- Warnings are a help, not a virus scanner. For example, they don't cover Word field codes that load other files. No warning doesn't mean a file is safe.
