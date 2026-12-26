# Releasing

1. Change `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and push.
2. On GitHub: **Actions**, **Release**, **Run workflow**. It takes about half an hour, and asks you once to let it use the certificate.
3. Look at the draft it leaves under **Releases**, and press **Publish**.

With **Rehearsal** ticked, everything is built and tried with a throwaway signature, and no draft is made.

## Once, before the first release

Apple must know who made the app, or a Mac refuses to open it. This needs a paid Apple Developer account.
The certificate carries the name on that account, and anyone who has the app can read it.

**The certificate.** In Xcode: Settings, Accounts, your team, Manage Certificates, **+**, **Developer ID Application**.
Only the account's holder can do this. Then right-click it, Export Certificate, and choose a password.

**The key** for Apple's check for malware. In App Store Connect: Users and Access, Integrations, Team Keys, **+**, with
the access **Developer**. Download the `.p8` file. Apple offers it only once.

**Give both to GitHub**, in the repository's Settings, Environments, **New environment**, named `release`. Tick
**Required reviewers** and add yourself, so that nothing can use them without you. Then add five environment secrets:

| Name | Value |
| --- | --- |
| `MAC_CERTIFICATE` | what `base64 -i Certificates.p12 \| pbcopy` puts on the clipboard |
| `MAC_CERTIFICATE_PASSWORD` | the password you chose |
| `APPLE_KEY` | the text in the `.p8` file |
| `APPLE_KEY_ID` | the key's ID, in the list of keys |
| `APPLE_ISSUER_ID` | the Issuer ID, above that list |

Delete the two files afterwards, or keep them where you keep passwords. They never belong in the repository.
