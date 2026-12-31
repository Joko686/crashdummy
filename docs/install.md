# Installing a released binary

Download the archive for your system from the
[releases page](https://github.com/Joko686/crashdummy/releases), unpack it and put
`crashdummy` somewhere on your `PATH`.

| System | Archive |
| --- | --- |
| Windows, x86-64 | `crashdummy-<version>-x86_64-pc-windows-msvc.zip` |
| Windows, ARM64 | `crashdummy-<version>-aarch64-pc-windows-msvc.zip` |
| Linux, x86-64 | `crashdummy-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM64 | `crashdummy-<version>-aarch64-unknown-linux-musl.tar.gz` |
| macOS, Intel | `crashdummy-<version>-x86_64-apple-darwin.tar.gz` |
| macOS, Apple silicon | `crashdummy-<version>-aarch64-apple-darwin.tar.gz` |

The Linux binaries are statically linked and do not depend on the distribution.

## Checking the download

`SHA256SUMS` in the same release lists the checksum of every archive. On Linux:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

On macOS use `shasum -a 256 --check --ignore-missing SHA256SUMS`, on Windows compare the
output of `Get-FileHash <archive>` in PowerShell with the line in the file.

With the [GitHub CLI](https://cli.github.com/) you can also verify that the archive was
built by this repository's release workflow:

```sh
gh attestation verify <archive> --repo Joko686/crashdummy
```

## Unsigned binaries

The binaries are not code-signed. macOS may refuse to start a downloaded one; remove
the quarantine mark with `xattr -d com.apple.quarantine crashdummy`. Windows SmartScreen
may ask before the first start.
