#!/usr/bin/env nu
# package-macos.nu — build the macOS ARM64 distribution: DMG, PKG and tar.gz.
#
# Contents of every package:
#   bop CLI (release build), zellij (MIT, pinned upstream release, checksum
#   verified), the Zellij layout and the bop WASM status plugin, BopDeck.app
#   with its Quick Look extension, the sample cards, LICENSE and
#   THIRD_PARTY_NOTICES.md.
#
# Signing: with no identity the app and binaries are ad-hoc signed (identity
# "-"). That is fine for local use; Gatekeeper will ask the user to approve the
# download once (see the README). Pass --identity "Developer ID Application: ..."
# to sign with a real identity. Notarisation is not done here, and no secret
# is read or written by this script.
#
# Requirements: macOS on Apple silicon, Xcode (the project targets the macOS 26
# SDK), a Rust toolchain with the wasm32-wasip1 target, curl, hdiutil, pkgbuild.
#
# Usage: nu scripts/package-macos.nu [--version 0.2.0] [--out dist] [--skip-app]

# Pinned upstream zellij. Keep in step with the zellij-tile version in
# crates/bop-zellij-plugin/Cargo.lock.
const ZELLIJ_VERSION = "0.43.1"
const ZELLIJ_SHA256 = "a09ea51f3d98427253de2b889bb04f1aa0850fbb034911c7a01b8f0194edba66"

def fail [msg: string] {
  error make { msg: $msg }
}

# Run an external command, fail loudly with its output when it exits non-zero.
def --wrapped must [cmd: string, ...args: string] {
  print $"  ($cmd) ($args | str join ' ')"
  let r = (do { ^$cmd ...$args } | complete)
  if $r.exit_code != 0 {
    print -e $r.stdout
    print -e $r.stderr
    fail $"($cmd) exited with ($r.exit_code)"
  }
  $r.stdout
}

def cargo_version [cargo_toml: string]: nothing -> string {
  open --raw $cargo_toml
    | lines
    | where ($it | str starts-with "version")
    | first
    | parse --regex 'version\s*=\s*"([^"]+)"'
    | get capture0.0
}

def install_text [ver: string]: nothing -> string {
  $"bop ($ver) for macOS \(Apple silicon\)

This build is not notarised. If macOS refuses to open it, remove the download
quarantine flag once:

  xattr -dr com.apple.quarantine <path to the .dmg, .pkg or extracted folder>

Install from the DMG:
  1. Drag BopDeck.app to Applications.
  2. Copy the command line tools and shared files:
       sudo cp -R bop/bin/* /usr/local/bin/
       sudo mkdir -p /usr/local/share/bop && sudo cp -R bop/share/bop/* /usr/local/share/bop/
  3. Register the Quick Look extension: open BopDeck.app once, then run
       qlmanage -r && qlmanage -r cache

The PKG does the same copy for you \(bop and zellij in /usr/local/bin,
shared files in /usr/local/share/bop, BopDeck.app in /Applications\).

Then, inside a git repository with at least one commit:
  bop init && bop new implement hello && bop dispatcher --once

Prerequisites: git and Nushell \(https://www.nushell.sh\), because the adapters
are Nushell scripts. `bop doctor` checks them.
"
}

def main [
  --version: string = ""  # Version label (default: read from crates/bop-cli/Cargo.toml)
  --out: string = "dist"  # Output directory, relative to the repository root
  --identity: string = "-"  # codesign identity ("-" = ad hoc)
  --skip-app              # Skip BopDeck.app (CLI-only package, for machines without Xcode)
] {
  if $nu.os-info.name != "macos" or $nu.os-info.arch != "aarch64" {
    fail "package-macos.nu builds the macOS ARM64 distribution; run it on an Apple silicon Mac"
  }
  let root = ($env.FILE_PWD | path dirname)
  let ver = if ($version | is-empty) {
    cargo_version ($root | path join "crates" "bop-cli" "Cargo.toml")
  } else {
    $version | str replace --regex '^v' ''
  }
  let name = $"bop-($ver)-macos-arm64"
  let out = ($root | path join $out)
  let work = ($out | path join $".work-($ver)")
  let stage = ($work | path join "stage")
  rm -rf $work
  mkdir $stage

  print $"-- bop ($ver) macOS arm64 package --"

  # 1. CLI
  print "\n-- bop CLI --"
  must cargo build --release --locked --manifest-path ($root | path join "Cargo.toml") -p bop
  let bop_bin = ($root | path join "target" "release" "bop")
  mkdir ($stage | path join "bin")
  cp $bop_bin ($stage | path join "bin" "bop")

  # 2. Zellij plugin (separate workspace, WASM only)
  print "\n-- zellij plugin --"
  let plugin_manifest = ($root | path join "crates" "bop-zellij-plugin" "Cargo.toml")
  must cargo build --release --locked --target wasm32-wasip1 --manifest-path $plugin_manifest
  let wasm = ($root | path join "crates" "bop-zellij-plugin" "target" "wasm32-wasip1" "release" "bop_zellij_plugin.wasm")
  let share = ($stage | path join "share" "bop")
  mkdir ($share | path join "plugins")
  cp $wasm ($share | path join "plugins" "bop-zellij-plugin.wasm")

  # 3. zellij (pinned, checksum verified)
  print "\n-- zellij --"
  let zdir = ($work | path join "zellij")
  mkdir $zdir
  let ztar = ($zdir | path join "zellij.tar.gz")
  let zurl = $"https://github.com/zellij-org/zellij/releases/download/v($ZELLIJ_VERSION)/zellij-aarch64-apple-darwin.tar.gz"
  must curl -fsSL --retry 3 -o $ztar $zurl
  let got = (open --raw $ztar | hash sha256)
  if $got != $ZELLIJ_SHA256 {
    fail $"zellij checksum mismatch: expected ($ZELLIJ_SHA256), got ($got)"
  }
  must tar -xzf $ztar -C $zdir
  cp ($zdir | path join "zellij") ($stage | path join "bin" "zellij")

  # 4. Layout, samples, notices
  print "\n-- layouts, samples, notices --"
  mkdir ($share | path join "layouts")
  open --raw ($root | path join "layouts" "bop.kdl")
    | str replace --all '$ROOT/target/debug/bop' 'bop'
    | save --force ($share | path join "layouts" "bop.kdl")
  must ditto ($root | path join "examples") ($share | path join "examples")
  # Card thumbnails and Finder icons; bop finds them in <prefix>/share/bop/scripts.
  mkdir ($share | path join "scripts")
  for s in ["render_card_thumbnail.swift", "set_card_icon.swift"] {
    cp ($root | path join "scripts" $s) ($share | path join "scripts" $s)
  }
  cp ($root | path join "LICENSE") ($share | path join "LICENSE")
  cp ($root | path join "THIRD_PARTY_NOTICES.md") ($share | path join "THIRD_PARTY_NOTICES.md")
  cp ($root | path join "macos" "bop" "Fonts" "OFL.txt") ($share | path join "NotoSansSymbols2-OFL.txt")
  let crates = (do { ^cargo tree --manifest-path ($root | path join "Cargo.toml") -p bop --edges normal --prefix none --format '{p} {l}' } | complete)
  if $crates.exit_code != 0 { fail "cargo tree failed" }
  $crates.stdout
    | str replace --all --regex ' \(/[^)]*\)' ''
    | lines
    | uniq
    | sort
    | str join "\n"
    | save --force ($share | path join "THIRD_PARTY_CRATES.txt")

  # 5. BopDeck.app (Quick Look extension is embedded by the Xcode project)
  let app = ($work | path join "BopDeck.app")
  if not $skip_app {
    print "\n-- BopDeck.app --"
    let dd = ($work | path join "derived")
    must xcodebuild -project ($root | path join "macos" "macos.xcodeproj") -scheme JobCardHost -configuration Release -derivedDataPath $dd ARCHS=arm64 ONLY_ACTIVE_ARCH=NO $"CODE_SIGN_IDENTITY=($identity)" CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= build
    let built = ($dd | path join "Build" "Products" "Release" "JobCardHost.app")
    if not ($built | path exists) { fail $"xcodebuild did not produce ($built)" }
    must ditto $built $app
    let ext = ($app | path join "Contents" "PlugIns" "bop.appex")
    if not ($ext | path exists) { fail "Quick Look extension missing from BopDeck.app" }
    must codesign --verify --deep --strict $app
  }

  # 6. Sign the command line tools
  print "\n-- sign --"
  for b in [($stage | path join "bin" "bop"), ($stage | path join "bin" "zellij")] {
    must codesign --force --sign $identity $b
  }

  # 7. DMG
  print "\n-- DMG --"
  mkdir $out
  let dmgdir = ($work | path join "dmg")
  mkdir ($dmgdir | path join "bop")
  must ditto $stage ($dmgdir | path join "bop")
  if not $skip_app { must ditto $app ($dmgdir | path join "BopDeck.app") }
  ^ln -s /Applications ($dmgdir | path join "Applications")
  install_text $ver | save --force ($dmgdir | path join "INSTALL.txt")
  cp ($root | path join "THIRD_PARTY_NOTICES.md") ($dmgdir | path join "THIRD_PARTY_NOTICES.md")
  cp ($root | path join "LICENSE") ($dmgdir | path join "LICENSE")
  let dmg = ($out | path join $"($name).dmg")
  rm -f $dmg
  must hdiutil create -volname $"bop ($ver)" -srcfolder $dmgdir -ov -format UDZO $dmg

  # 8. PKG
  print "\n-- PKG --"
  let pkgroot = ($work | path join "pkgroot")
  mkdir ($pkgroot | path join "usr" "local" "bin")
  mkdir ($pkgroot | path join "usr" "local" "share")
  must ditto ($stage | path join "bin") ($pkgroot | path join "usr" "local" "bin")
  must ditto $share ($pkgroot | path join "usr" "local" "share" "bop")
  if not $skip_app {
    mkdir ($pkgroot | path join "Applications")
    must ditto $app ($pkgroot | path join "Applications" "BopDeck.app")
  }
  let plist = ($work | path join "components.plist")
  must pkgbuild --analyze --root $pkgroot $plist
  # Install the app where we put it, never "relocate" to an older copy elsewhere.
  if not $skip_app {
    must plutil -replace 0.BundleIsRelocatable -bool "false" $plist
  }
  let pkg = ($out | path join $"($name).pkg")
  rm -f $pkg
  must pkgbuild --root $pkgroot --component-plist $plist --identifier sh.bop.pkg --version $ver --install-location / $pkg

  # 9. tar.gz of the same tree
  print "\n-- tar.gz --"
  let tardir = ($work | path join $name)
  must ditto $stage $tardir
  if not $skip_app { must ditto $app ($tardir | path join "BopDeck.app") }
  cp ($root | path join "THIRD_PARTY_NOTICES.md") ($tardir | path join "THIRD_PARTY_NOTICES.md")
  cp ($root | path join "LICENSE") ($tardir | path join "LICENSE")
  install_text $ver | save --force ($tardir | path join "INSTALL.txt")
  let tgz = ($out | path join $"($name).tar.gz")
  must tar -czf $tgz -C $work $name

  # 10. Checksums
  print "\n-- checksums --"
  cd $out
  let sums = (do { ^shasum -a 256 $"($name).dmg" $"($name).pkg" $"($name).tar.gz" } | complete)
  if $sums.exit_code != 0 { fail "shasum failed" }
  $sums.stdout | save --force "SHA256SUMS"
  rm -rf $work
  print $sums.stdout
  print $"done: ($out)"
}
