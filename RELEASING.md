# Releasing

1. Change `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and push.
2. On GitHub: **Actions**, **Release**, **Run workflow**. It takes about half an hour, and asks you once to let it use the certificate.
3. Look at the draft it leaves under **Releases**, and press **Publish**.

With **Rehearsal** ticked, everything is built and tried with a throwaway signature, and no draft is made.

## Once, before the first release

Apple must know who made the app, or a Mac refuses to open it. This needs a paid Apple Developer account.
The certificate carries the name on that account, and anyone who has the app can read it.

**The certificate.** Only the account's holder can make it. Not in Xcode, which may call the holder "Admin" and refuse:

1. In Keychain Access: menu Keychain Access, Certificate Assistant, **Request a Certificate From a Certificate
   Authority**. Enter your email address, choose **Saved to disk**, and save the file.
2. On [developer.apple.com](https://developer.apple.com/account/resources/certificates/add): choose **Developer ID
   Application**, then **G2 Sub-CA** if it asks, give it that file, and download the certificate.
3. Double-click the certificate. In Keychain Access, under **login** and **My Certificates**, right-click
   **Developer ID Application**, choose **Export**, and set a password. That is `Certificates.p12`.

**The key** for Apple's check for malware. In App Store Connect: Users and Access, Integrations, Team Keys, **+**, with
the access **Developer**. The first time, the holder has to press **Request Access** there. Download the `.p8` file. Apple offers it only once.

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
