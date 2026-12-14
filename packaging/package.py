#!/usr/bin/env python3
"""Build native kkode packages into target/packages without installing the app."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

from notices import write_notices

ROOT = Path(__file__).resolve().parent.parent
APP_ID = "dev.kkode.app"


def run(*args):
    subprocess.run([str(arg) for arg in args], cwd=ROOT, check=True)


def copy(source, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)


def legal_files(output):
    """The project license and third-party notices for every package.

    The notices are zipped: they're 2.4 MB of very repetitive text, and 0.1 MB zipped.
    """
    notices, _ = write_notices(output / "legal")
    archive = output / "legal" / "THIRD-PARTY-NOTICES.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as file:
        for path in notices:
            # A fixed date, so unchanged notices give the same file in every release.
            entry = zipfile.ZipInfo(path.name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = 0o644 << 16
            file.writestr(entry, path.read_bytes(), compresslevel=9)
    return [archive, ROOT / "LICENSE"]


def mac_architectures(path):
    return subprocess.check_output(["lipo", "-archs", str(path)], text=True).split()


def report_size(app, arch):
    """Print what's in the finished app, and check its programs are for one kind of Mac."""
    want = {"arm64": "arm64", "x64": "x86_64"}[arch]
    program = app / "Contents/MacOS/kkode"
    if mac_architectures(program) != [want]:
        raise SystemExit(f"{program.name} should only contain {want}, not {mac_architectures(program)}")
    files = [path for path in app.rglob("*") if path.is_file() and not path.is_symlink()]
    files.sort(key=lambda path: path.stat().st_size, reverse=True)
    print(f"kkode.app is {sum(path.stat().st_size for path in files) / 1e6:.1f} MB installed:")
    for path in files[:5]:
        print(f"  {path.stat().st_size / 1e6:5.1f} MB  {path.relative_to(app)}")


def macos(binary, output, version, arch, legal, *, strip_symbols):
    app = output / "kkode.app"
    if app.exists():
        shutil.rmtree(app)
    contents = app / "Contents"
    executable = contents / "MacOS/kkode"
    copy(binary, executable)
    if strip_symbols:
        run("xcrun", "strip", "-x", executable)
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    for path in legal:
        copy(path, resources / path.name)
    # Give each release a fresh resource path so macOS can refresh a cached icon.
    icon = resources / f"kkode-{version}.icns"
    with tempfile.TemporaryDirectory(suffix=".iconset", dir=output) as temp:
        iconset = Path(temp)
        for size in [16, 32, 128, 256, 512]:
            for scale in [1, 2]:
                suffix = "@2x" if scale == 2 else ""
                run("sips", "-z", size * scale, size * scale, ROOT / "packaging/icon-1024.png", "--out", iconset / f"icon_{size}x{size}{suffix}.png")
        run("iconutil", "-c", "icns", iconset, "-o", icon)
    info = {
        "CFBundleName": "kkode", "CFBundleDisplayName": "kkode",
        "CFBundleIdentifier": APP_ID, "CFBundleExecutable": "kkode",
        "CFBundleIconFile": icon.name, "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version, "CFBundleVersion": version,
        "LSMinimumSystemVersion": "13.0", "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
    }
    with (contents / "Info.plist").open("wb") as file:
        plistlib.dump(info, file)
    # Developer ID signing (for notarized releases) when an identity is set; ad hoc otherwise.
    identity = os.environ.get("KKODE_MACOS_SIGN_APP_IDENTITY")
    sign = ["codesign", "--force", "--sign", identity or "-"]
    if identity:
        sign += ["--options", "runtime", "--timestamp"]
        if os.environ.get("KKODE_MACOS_KEYCHAIN"):
            sign += ["--keychain", os.environ["KKODE_MACOS_KEYCHAIN"]]
    run(*sign, app)
    run("codesign", "--verify", "--deep", "--strict", app)
    archive = output / f"kkode-{version}-macos-{arch}.tar.gz"
    with tarfile.open(archive, "w:gz") as file:
        file.add(app, arcname="kkode.app")
    report_size(app, arch)
    dmg = output / f"kkode-{version}-macos-{arch}.dmg"
    build_dmg(app, dmg, icon, version)
    notarize_dmg(app, dmg)
    return [archive, dmg]


def build_dmg(app, dmg, icon, version):
    """The drag-to-install DMG: kkode.app, an arrow, then an Applications link.

    hdiutil alone makes a plain folder window; the layout lives in the volume's
    .DS_Store, which dmgbuild writes without scripting Finder (so it works in CI).
    The background is packaging/dmg/background.png (and @2x), rendered from
    background.html; the icon positions below must match it.
    """
    try:
        import dmgbuild
    except ImportError:
        raise SystemExit("The macOS DMG needs dmgbuild: python3 -m pip install dmgbuild")
    dmg.unlink(missing_ok=True)
    dmgbuild.build_dmg(str(dmg), f"kkode {version} Installer", settings={
        "files": [str(app)],
        "symlinks": {"Applications": "/Applications"},
        "format": "UDZO",
        "icon": str(icon),
        "background": str(ROOT / "packaging/dmg/background.png"),
        # The window's height includes its title bar, so the content is 640x400.
        "window_rect": ((200, 120), (640, 433)),
        "default_view": "icon-view",
        "show_toolbar": False,
        "show_status_bar": False,
        "show_sidebar": False,
        "show_tab_view": False,
        "show_pathbar": False,
        "icon_size": 112,
        "text_size": 13,
        "icon_locations": {app.name: (170, 215), "Applications": (470, 215)},
    })


def notarize_dmg(app, dmg):
    """Sign, notarize and staple the DMG, and check Gatekeeper accepts its app."""
    identity = os.environ.get("KKODE_MACOS_SIGN_APP_IDENTITY")
    if not identity:
        return
    keychain = os.environ.get("KKODE_MACOS_KEYCHAIN")
    sign = ["codesign", "--force", "--timestamp", "--sign", identity]
    if keychain:
        sign += ["--keychain", keychain]
    run(*sign, dmg)
    profile = os.environ.get("KKODE_MACOS_NOTARY_PROFILE")
    if not profile:
        print("KKODE_MACOS_NOTARY_PROFILE is not set; the DMG is signed but not notarized")
        return
    submit = ["xcrun", "notarytool", "submit", dmg, "--keychain-profile", profile, "--wait"]
    if keychain:
        submit += ["--keychain", keychain]
    result = subprocess.run([str(arg) for arg in submit], cwd=ROOT, capture_output=True, text=True)
    print(result.stdout, result.stderr, sep="")
    # notarytool exits 0 even when Apple rejects the upload; check the status line.
    if result.returncode != 0 or "status: Accepted" not in result.stdout:
        raise SystemExit("Apple did not accept the DMG for notarization (run `xcrun notarytool log <id>` for details)")
    run("xcrun", "stapler", "staple", dmg)
    run("xcrun", "stapler", "validate", dmg)
    run("spctl", "--assess", "--type", "open", "--context", "context:primary-signature", "--verbose", dmg)
    run("spctl", "--assess", "--type", "execute", "--verbose", app)


def linux(binary, output, version, arch, legal):
    packages = []
    with tempfile.TemporaryDirectory(dir=output) as temp:
        stage = Path(temp)
        copy(binary, stage / "usr/bin/kkode")
        copy(ROOT / "packaging/dev.kkode.app.desktop", stage / "usr/share/applications/dev.kkode.app.desktop")
        copy(ROOT / "packaging/icon-1024.png", stage / "usr/share/icons/hicolor/1024x1024/apps/dev.kkode.app.png")
        for path in legal:
            copy(path, stage / "usr/share/doc/kkode" / path.name)
        archive = output / f"kkode-{version}-linux-{arch}.tar.gz"
        with tarfile.open(archive, "w:gz") as file:
            file.add(stage / "usr", arcname="usr")
        # Generate an installable Debian/Ubuntu package when the native tool is available.
        packages.append(archive)
        if shutil.which("dpkg-deb"):
            deb_arch = {"x64": "amd64", "arm64": "arm64"}[arch]
            control = stage / "DEBIAN/control"
            control.parent.mkdir()
            control.write_text(
                f"Package: kkode\nVersion: {version}\nArchitecture: {deb_arch}\n"
                "Maintainer: kkode\nSection: devel\nPriority: optional\n"
                "Depends: libc6 (>= 2.35), libgcc-s1, libstdc++6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libwayland-client0, libvulkan1, fonts-dejavu-core\n"
                "Recommends: git, xdg-utils, xdg-desktop-portal\n"
                "Description: Native workspace for coding agents\n",
                encoding="utf-8",
            )
            # Include exactly the dynamic dependencies of this build, rather than guessing an ABI.
            with tempfile.TemporaryDirectory(dir=output) as scan_temp:
                scan = Path(scan_temp)
                (scan / "debian").mkdir()
                (scan / "debian/control").write_text("Source: kkode\n\nPackage: kkode\nArchitecture: any\nDescription: Native workspace for coding agents\n", encoding="utf-8")
                dependencies = subprocess.check_output(
                    ["dpkg-shlibdeps", "-O", str(stage / "usr/bin/kkode")],
                    cwd=scan, text=True,
                )
            dynamic = next(line.split("=", 1)[1] for line in dependencies.splitlines() if line.startswith("shlibs:Depends="))
            content = control.read_text(encoding="utf-8")
            content = re.sub(r"^Depends: .+$", f"Depends: {dynamic}, libvulkan1, libwayland-client0, libxkbcommon-x11-0, fonts-dejavu-core", content, flags=re.MULTILINE)
            control.write_text(content, encoding="utf-8")
            deb = output / f"kkode-{version}-linux-{arch}.deb"
            run("dpkg-deb", "--root-owner-group", "--build", stage, deb)
            packages.append(deb)
        return packages


def windows(binary, output, version, arch, legal):
    archive = output / f"kkode-{version}-windows-{arch}.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as file:
        file.write(binary, "kkode/kkode.exe")
        for path in legal:
            file.write(path, f"kkode/{path.name}")
    return [archive]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skip-build", action="store_true", help="package the existing native executable")
    parser.add_argument("--profile", choices=["release", "debug"], default="release")
    args = parser.parse_args()
    system = platform.system()
    if not args.skip_build:
        command = ["cargo", "build", "--locked"]
        if args.profile == "release":
            command.append("--release")
            if system == "Darwin":
                command.extend(["--config", 'profile.release.lto="fat"'])
        run(*command)
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version=1", "--locked"], cwd=ROOT))
    package = next(package for package in metadata["packages"] if package["name"] == "kkode")
    target = Path(metadata["target_directory"])
    output = target / "packages"
    output.mkdir(parents=True, exist_ok=True)
    binary = target / args.profile / ("kkode.exe" if system == "Windows" else "kkode")
    if not binary.is_file():
        raise SystemExit(f"Missing native binary: {binary}")
    machine = platform.machine().lower()
    arch = {"aarch64": "arm64", "arm64": "arm64", "amd64": "x64", "x86_64": "x64"}.get(machine)
    if not arch:
        raise SystemExit(f"Unsupported architecture: {machine}")
    build = {"Darwin": macos, "Linux": linux, "Windows": windows}.get(system)
    if not build:
        raise SystemExit(f"Unsupported operating system: {system}")
    options = {"strip_symbols": args.profile == "release"} if system == "Darwin" else {}
    packages = build(binary, output, package["version"], arch, legal_files(output), **options)
    checksums = output / f"SHA256SUMS-{system.lower()}-{arch}.txt"
    checksums.write_text("".join(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n" for path in packages), encoding="utf-8")
    print("\n".join(str(path) for path in [*packages, checksums]))


if __name__ == "__main__":
    main()
