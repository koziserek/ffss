# The archives the tests read

Each was made by the usual program for its kind, so that the tests read
what those programs write and not what ffss writes itself. They all
hold the same small tree, packed on the 4th of March 2026:

```
hello.txt            "Hello from the archive"
docs/letter.txt      "Dear Anna"
docs/long.txt        2000 lines, "line N of a long text"
docs/tax/2026.csv    "1,2,3"
empty/               a folder with nothing in it
```

| File | Made with |
| --- | --- |
| `sample.zip` | Info-ZIP: `zip -r` |
| `sample.7z` | p7zip: `7z a` |
| `sample.tar` and the packed ones | `bsdtar -cf`, then `gzip`, `bzip2`, `xz`, `zstd`, `lz4`, `lzip`, `xz --format=lzma` |
| `sample.xar` | `xar -cf` |
| `rockridge.iso`, `joliet.iso`, `plain.iso` | `xorriso -as mkisofs` with `-R`, `-J`, `--norock` |
| `sample.cab` | `gcab -c -z` (a cabinet has no empty folders) |
| `sample.cpio` | `cpio -o -H newc` |
| `sample.a` | `ar rc` (flat: three of the files) |
| `sample.deb` | `ar rc` of `debian-binary` and a `data.tar.gz`, as a Debian package is |
| `hello.txt.gz` | `gzip` |
| `locked.zip` | Info-ZIP: `zip -r -e`, with the password `open sesame`. It holds `hello.txt` and `docs/letter.txt` only. The archives locked in the other ways (ZIP with AES, 7z, RAR) are made by the tests themselves, with the libraries: none of the programs that make them was at hand. |
| `sample.rar` | the `rar-rs` library, since the RAR program may not be passed on. libarchive's `bsdtar` reads it the same. |
| `stored.lzh` | by hand, two files stored without packing: no program that writes LZH is free to pass on |

RAR and LZH were also checked by hand against the archives that
libarchive tests itself with, which the RAR and LHA programs made: of
its 128 RAR, LZH, CAB, 7z and ISO samples that it unpacks itself, ffss
unpacks 116 to the same bytes. The rest are hard links in RAR, 7z
packed with zstd, a CAB with names in a Japanese code page, and two
rare kinds of ISO.
