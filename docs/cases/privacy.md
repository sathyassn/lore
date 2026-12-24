# Cases of lore privacy

`lore privacy` searches Markdown documents for private data.

- **State on 24 December 2026:** on main in an earlier form. It reads `lore.json`, knows no kinds that are switched off, and hides file names unless asked.
- **Planned:** the new settings for 30 December 2026.
- **Cases:** 12, and the [rules for every command](every-command.md), which also explain the columns.

All cases wait for the new settings. Some may hold on main already. They stay open until a named test proves them with `lore.yaml`.

| # | Case | What Lore does | What the user reads | Test |
|---|---|---|---|---|
| privacy-1 | Nothing found | Exit 0. Says what was read and what was not. | `14 documents read, 0 findings. Not read: 6 files that are not Markdown.` | open: settings |
| privacy-2 | A key or token in a document | Exit 1. File, line and kind. The value itself is never printed. | `stops   guides/deploy.md:41: secret (github-token), value hidden` | open: settings |
| privacy-3 | An address, a home path or a private network address | Reported by kind. In the two personal sets the kinds address and home path are off. | `stops   guides/setup.md:12: path (linux-home-path)` | open: settings |
| privacy-4 | A report that is not a fault | Allowed by one line in lore.yaml that names file and kind. No mark inside the document. | `privacy: allow: [{file: guides/setup.md, kind: email-address}]` | open: settings |
| privacy-5 | PDFs, pictures and other files | Not read, and the count is said every time. Silence would look like a clean result. | `Not read: 6 files that are not Markdown.` | open: settings |
| privacy-6 | A file that is not UTF-8 or too large | Reported, not searched. Exit 2, as with privacy-12. | `notes/old-letter.md: not UTF-8, not searched.` | open: settings |
| privacy-7 | A taken-over folder | Private data stops from the first day, also with enforce: list. Old findings are shown by adopt in its first step. | `stops   docs/plan/servers.md:7: network (rfc1918-ip)` | open: settings |
| privacy-8 | Older versions in the Git history | Not searched. CodeFlow's secret scan does that. | `Only the files as they are now were read.` | open: settings |
| privacy-9 | No lore.yaml | Works without settings: every Markdown file below the folder is read. | `9 documents read (no lore.yaml).` | open: settings |
| privacy-10 | allow_emails, allow_private_ips, allow_paths | All three settings of main stay beside the new form. | `0 found, 2 allowed by lore.yaml` | open: settings |
| privacy-11 | A private value stands in a file name | Hidden, also now that names are shown. Main does so today. | `stops   guides/[hidden].md:1: private data in the file name (email-address)` | open: settings |
| privacy-12 | A folder that cannot be read | Exit 2, also when nothing was found elsewhere. | `Scan incomplete. Could not read drafts/private/.` | open: settings |
