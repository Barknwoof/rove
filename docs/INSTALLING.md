# Installing Rove on a computer

These are test builds from the newest code, made each night. There is no public release yet: Rove has no licence, and
the check of its name is open (PROJECT_STATUS.md).

## Get a build
1. Sign in to GitHub. It gives build files only to people who are signed in.
2. Open [Desktop packages](https://github.com/Barknwoof/rove/actions/workflows/desktop.yml), then the newest run with a
   green tick.
3. Under **Artifacts**, take `rove-macOS-unsigned`, `rove-Windows-unsigned` or `rove-Linux-unsigned` and unpack it.
   Files are kept for 30 days.

The builds are **unsigned**: no developer account vouches for them, so macOS and Windows warn before the first start.
`SHA256SUMS.txt` in each download shows whether a file arrived whole. It does not prove who made it.

## macOS
For Apple silicon and Intel, built for macOS 11 or newer.
1. Open the `.dmg` and drag Rove onto Applications.
2. Open Rove. macOS refuses. Press **Done**, not *Move to Bin*.
3. Go to **System Settings > Privacy & Security**, scroll to Security, press **Open Anyway** next to Rove and confirm.
   The button is there for about an hour after step 2.

Each new version needs steps 2 and 3 again. Because an unsigned app has no lasting identity, macOS may also ask again
whether Rove may read its saved server logins: choose **Always Allow**.

To remove it, move Rove from Applications to the Bin.

## Windows
For Windows 10 (version 1809) or newer on Intel and AMD. Windows 11 on ARM runs it through its built-in emulation.
1. Run the `setup.exe`. Windows may say that it protected your PC: press **More info**, then **Run anyway**.
2. Follow the steps. It installs for you alone and needs no administrator.

If **Smart App Control** is on, Windows blocks unsigned programs and has no exception for a single one. Only a signed
build helps there. Turning Smart App Control off lowers the protection of the whole computer, so we do not suggest it.

A newer setup replaces the old version and closes Rove first. To remove it, use **Settings > Apps > Installed apps**.

## Linux
For 64-bit Intel and AMD with the C library 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later ones.

| System | Install | Remove |
|---|---|---|
| Debian, Ubuntu | `sudo apt install ./rove_*.deb` | `sudo apt remove rove` |
| Fedora | `sudo dnf install ./rove-*.rpm` | `sudo dnf remove rove` |
| Others | unpack the `.tar.gz` and follow its `INSTALL.txt` | the same file says how |

Logins for servers need GNOME Keyring, KWallet or another Secret Service.

## Your library stays
Removing Rove leaves the library, play history and settings in place, so that a later install finds them:
`~/Library/Application Support/Rove` on macOS, `%LOCALAPPDATA%\Rove` on Windows, `~/.local/share/rove` on Linux.
Delete that folder yourself to start afresh. A newer version may upgrade the library, and older ones then refuse to open it.

## Known limits
- Rove does not update itself.
- No AppImage: the part that starts every AppImage contains libfuse, which is under the LGPL (LICENSING.md section 5).
- No packages for Linux or Windows on ARM.
- The icon is provisional.

## Building the packages yourself
`packaging/notices/generate.sh`, then `packaging/macos/build.sh`, `packaging/windows/build.ps1` or
`packaging/linux/build.sh`, each on its own system. They write to `target/packages`. The workflow
`.github/workflows/desktop.yml` does the same and then installs, starts and removes each package on a fresh system.
