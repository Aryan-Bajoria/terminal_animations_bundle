# Maintainer: Aryan Bajoria
pkgname=anim-studio
pkgver=0.2.0
pkgrel=1
pkgdesc="Unified 60 FPS ANSI & Ratatui studio for every terminal animation bundle over a transparent native background"
arch=('x86_64' 'aarch64')
url="https://github.com/Aryan-Bajoria/terminal_animations_bundle"
license=('MIT')
depends=('gcc-libs' 'glibc')
makedepends=('cargo')
# The whole workspace is published as one GitHub tag archive (tag v$pkgver).
source=("terminal_animations_bundle-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
# The v$pkgver tag is not published yet, so no checksum can be computed offline.
# Run `updpkgsums` after pushing the tag to replace SKIP with the real sha256.
sha256sums=('SKIP')
_srcdir=terminal_animations_bundle-$pkgver

prepare() {
    cd "$srcdir/$_srcdir"
    export RUSTUP_TOOLCHAIN=stable
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
    cd "$srcdir/$_srcdir"
    export RUSTUP_TOOLCHAIN=stable
    export CARGO_TARGET_DIR=target
    cargo build --frozen --release -p anim-studio --bin anim-studio
}

check() {
    # The resize_after* frame-budget tests time 8 ms frames on the build machine,
    # so they are left to CI instead of failing on slow or busy builders.
    cd "$srcdir/$_srcdir"
    export RUSTUP_TOOLCHAIN=stable
    export CARGO_TARGET_DIR=target
    cargo test --frozen --release -p anim-studio -- --skip resize_after
}

package() {
    cd "$srcdir/$_srcdir"
    install -Dm755 "target/release/anim-studio" "$pkgdir/usr/bin/anim-studio"
    install -Dm644 "LICENSE" "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
    install -Dm644 "README.md" "$pkgdir/usr/share/doc/$pkgname/README.md"
}
