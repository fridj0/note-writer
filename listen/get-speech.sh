#!/usr/bin/env bash
# Download what nw needs to write down what's said: a model that turns English speech into text
# (NVIDIA's Parakeet TDT 0.6b v2) and a small one that notices when someone is talking.
# It's 460 MB to download, and takes 660 MB once unpacked.
set -euo pipefail
from=https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models
name=sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8
speech="${XDG_DATA_HOME:-$HOME/.local/share}/nw/speech"
sums='742e2e690c0e3c4196a7563c78152828e6c11a8c91f8c9152844ea8541355837  encoder.int8.onnx
b6678f0e972a038eb45f0f891c3a6be4a810131570e1d4b4702112a7b5aacfbb  encoder.int8.weights
4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41  decoder.int8.onnx
77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428  joiner.int8.onnx
ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d  tokens.txt
9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6  silero_vad.onnx'
right() { (cd "$1" && sha256sum --check --quiet --strict <<< "$sums"); }

if [ -d "$speech" ] && right "$speech" 2>/dev/null; then
    echo "Everything is there already, in $speech"
    exit
fi
for tool in curl tar bzip2; do
    command -v "$tool" >/dev/null || { echo "This needs $tool. To add it:  sudo pacman -S $tool" >&2; exit 1; }
done
mkdir -p "$(dirname "$speech")"
# It can carry on from where it got to if it's stopped.
new="$speech.new"
mkdir -p "$new"
curl --fail --location --continue-at - --progress-bar --output "$new/model.tar.bz2" "$from/$name.tar.bz2"
curl --fail --location --silent --show-error --output "$new/silero_vad.onnx" "$from/silero_vad.onnx"
echo "Unpacking…"
tar --extract --bzip2 --file "$new/model.tar.bz2" --directory "$new" --strip-components 1 --no-same-owner
if ! right "$new"; then
    rm -rf "$new"
    echo "What was downloaded isn't what it should be, so it has been deleted." >&2
    exit 1
fi
rm -rf "$new/model.tar.bz2" "$new/test_wavs" "$new/bpe.vocab"
rm -rf "$speech"
mv "$new" "$speech"
echo "Done. Ctrl+L in nw starts writing down what's said."
