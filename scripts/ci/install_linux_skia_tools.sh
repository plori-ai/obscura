#!/usr/bin/env bash
set -euo pipefail

key=$(mktemp)
trap 'rm -f "$key"' EXIT
curl --fail --silent --show-error --location https://apt.llvm.org/llvm-snapshot.gpg.key -o "$key"
fingerprint=$(gpg --batch --show-keys --with-colons "$key" | awk -F: '$1 == "fpr" && !seen++ {print $10}')
test "$fingerprint" = 6084F3CF814B57C1CF12EFD515CF4D18AF4F7421
sudo install -D -m 0644 "$key" /etc/apt/keyrings/obscura-llvm.asc
printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/obscura-llvm.asc] https://apt.llvm.org/jammy/ llvm-toolchain-jammy-18 main' |
    sudo tee /etc/apt/sources.list.d/obscura-llvm.list >/dev/null
sudo apt-get update
sudo apt-get install -y --no-install-recommends clang-18 libclang-18-dev llvm-18-dev libfontconfig1-dev ninja-build
echo '/usr/lib/llvm-18/bin' >> "$GITHUB_PATH"
echo 'LIBCLANG_PATH=/usr/lib/llvm-18/lib' >> "$GITHUB_ENV"
