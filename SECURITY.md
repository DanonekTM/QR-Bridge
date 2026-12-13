# Security

## Reporting a vulnerability

Please report security problems privately via the repository's **Security → Report a
vulnerability** page (GitHub private vulnerability reporting), not in public issues.
We aim to reply within 7 days.

## What QR-Bridge does with your data

- Reads the clipboard only when you ask (shortcut, `--trigger`, Retry, Read clipboard now).
- Makes the QR code locally. The link is never sent anywhere, written to disk or logged.
- Makes network requests only when you click **Check for Updates**.

## Update checks

A manual update check does exactly this:

1. HTTPS GET `https://github.com/<repo>/releases/latest/download/qr-bridge-manifest.json`
   and the matching `.sig`. Redirects are followed only to `github.com` paths of the same
   repository, or to `objects.githubusercontent.com` / `release-assets.githubusercontent.com`
   (at most 4 hops, HTTPS only). Responses are capped at 64 KiB (manifest) and 512 bytes (signature), the whole check
   has a timeout, and one network failure is retried once.
2. Verifies the Ed25519 signature over the exact manifest bytes against the public keys
   built into the app (`TRUSTED_KEYS_HEX` in `src/updates/mod.rs`).
3. Rejects the manifest if it is expired, not yet valid, for another repository or channel,
   a pre-release, a downgrade, or if any artifact URL is not a release asset of that version
   in the same repository.
4. If everything checks out and the version is newer, offers to open the release page.
   QR-Bridge never downloads or runs installers.

Any failure is shown as an error and nothing else happens (fail closed).

### Release signing key

- The private key never lives in this repository. Release CI reads it from the
  `QB_SIGNING_KEY` secret (hex seed) in the protected `release` environment.
- Create a key: `cargo run -p qb-release -- keygen <path>` (writes the seed with mode 0600
  and prints the public key). Put the public key in `TRUSTED_KEYS_HEX`.

### Rotating the key

1. Generate a new key.
2. Sign a transition with the **current** key:
   `echo "[$(QB_SIGNING_KEY_FILE=old.key cargo run -q -p qb-release -- transition <new-pubkey-hex> false)]" > transitions.json`
   (use `true` instead of `false` to stop trusting the old key for this manifest).
3. Release with `QB_KEY_TRANSITIONS=transitions.json` set and the manifest signed by the
   **new** key. Installed apps accept the new key because the transition is signed by a key
   they already trust.
4. In that release, also add the new public key to `TRUSTED_KEYS_HEX`, so later releases no
   longer need the transition.

### If the signing key is compromised

A transition signed by a stolen key can't be trusted, so:

1. Remove the compromised key from `TRUSTED_KEYS_HEX`, add a new one, and publish a release.
   Announce it in the release notes and README.
2. Users must install that release manually, after checking it as below from a fresh checkout.
   Apps that still trust the old key can't tell a forged update notice from a real one, but they only ever
   open a release page in this repository: an attacker also needs to publish a release here.
3. Revoke the GitHub secret and rotate repository credentials.

## Verifying a download

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

This only catches a damaged download: someone who can replace an installer on the release page
can replace `SHA256SUMS` too. To check the file against the signed manifest, put
`qr-bridge-manifest.json` and `qr-bridge-manifest.json.sig` from the same release next to it,
then run this from a checkout of this repository (needs Rust):

```sh
cargo run -p qb-release -- verify /path/to/qr-bridge-manifest.json 0.0.0
```

It must print `OK` next to your file's name. It fails if the signature or a hash is wrong.

### Build provenance

Releases after 0.1.3 also have build provenance: a signed record, stored by GitHub, that the
installer was built by this repository's GitHub Actions and from which commit. Check it with the
[GitHub CLI](https://cli.github.com) (run `gh auth login` first):

```sh
gh attestation verify qr-bridge-linux-amd64.deb --repo DanonekTM/QR-Bridge
```
