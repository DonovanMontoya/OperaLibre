#!/bin/sh
# Build the scratch audiobook library used for the website's screenshots.
#
#   sh demo-source/screenshot-library.sh /tmp/operalibre-shots/library
#
# Needs curl and ffmpeg. It downloads the opening chapters of five LibriVox
# recordings from the Internet Archive (about 100 MB), tags them, embeds the
# covers from screenshot-covers/, and adds the website's Alice excerpt with its
# EPUB and sentence map. Nothing here is deployed; it only appears in captures.
set -eu

out=${1:?Usage: screenshot-library.sh <library-folder>}
here=$(cd "$(dirname "$0")" && pwd)
alice="$here/../public/product-demo/demo/alice"
cache="$out/.downloads"
mkdir -p "$cache"

# book <folder> <cover> <author> <narrator> <genre> <year> <archive-item> <file> <chapter title> <track>
book() {
  if [ ! -s "$cache/$8" ]; then
    curl -fsSL --retry 2 -o "$cache/$8" "https://archive.org/download/$7/$8"
  fi
  mkdir -p "$out/$1"
  ffmpeg -v error -y -i "$cache/$8" -i "$here/screenshot-covers/$2.png" \
    -map 0:a -map 1:v -c:a copy -c:v mjpeg -q:v 3 -id3v2_version 3 -map_metadata -1 \
    -metadata title="$9" -metadata album="$1" -metadata artist="$3" -metadata album_artist="$3" \
    -metadata composer="$4" -metadata genre="$5" -metadata date="$6" -metadata publisher="LibriVox" \
    -metadata:s:v title="Album cover" -metadata:s:v comment="Cover (front)" -disposition:v attached_pic \
    "$out/$1/${10} $9.mp3"
}

book "Pride and Prejudice" pride "Jane Austen" "Karen Savage" Classics 1813 pride_prejudice_krs_librivox pride_and_prejudice_01_austen_64kb.mp3 "Chapter 1" 01
book "Pride and Prejudice" pride "Jane Austen" "Karen Savage" Classics 1813 pride_prejudice_krs_librivox pride_and_prejudice_02_austen_64kb.mp3 "Chapter 2" 02
book "Pride and Prejudice" pride "Jane Austen" "Karen Savage" Classics 1813 pride_prejudice_krs_librivox pride_and_prejudice_03_austen_64kb.mp3 "Chapter 3" 03
book "Frankenstein" frankenstein "Mary Shelley" "Cori Samuel" Gothic 1818 frankenstein_cs_librivox frankenstein_02_shelley_64kb.mp3 "Letter I" 01
book "Frankenstein" frankenstein "Mary Shelley" "Cori Samuel" Gothic 1818 frankenstein_cs_librivox frankenstein_03_shelley_64kb.mp3 "Letter II" 02
book "Frankenstein" frankenstein "Mary Shelley" "Cori Samuel" Gothic 1818 frankenstein_cs_librivox frankenstein_04_shelley_64kb.mp3 "Letter III" 03
book "Treasure Island" treasure "Robert Louis Stevenson" "Adrian Praetzellis" Adventure 1883 treasure_island_ap_librivox treasure_island_01-02_stevenson_64kb.mp3 "At the Admiral Benbow" 01
book "Treasure Island" treasure "Robert Louis Stevenson" "Adrian Praetzellis" Adventure 1883 treasure_island_ap_librivox treasure_island_03-04_stevenson_64kb.mp3 "The Black Spot" 02
book "The Adventures of Sherlock Holmes" holmes "Arthur Conan Doyle" "Ruth Golding" Mystery 1892 adventures_sherlock_holmes_rg_librivox adventuresholmes_01_doyle_64kb.mp3 "A Scandal in Bohemia, Part 1" 01
book "The Adventures of Sherlock Holmes" holmes "Arthur Conan Doyle" "Ruth Golding" Mystery 1892 adventures_sherlock_holmes_rg_librivox adventuresholmes_02_doyle_64kb.mp3 "A Scandal in Bohemia, Part 2" 02
book "Moby-Dick" moby "Herman Melville" "Stewart Wills" Adventure 1851 moby_dick_librivox mobydick_001_002_melville_64kb.mp3 "Loomings" 01
book "Moby-Dick" moby "Herman Melville" "Stewart Wills" Adventure 1851 moby_dick_librivox mobydick_003_melville_64kb.mp3 "The Spouter-Inn" 02

# The website's own demo excerpt, with its companion ebook and sentence map.
name="Alice's Adventures in Wonderland"
mkdir -p "$out/$name"
ffmpeg -v error -y -i "$alice/alice-demo.mp3" -i "$here/screenshot-covers/alice.png" \
  -map 0:a -map 1:v -c:a copy -c:v mjpeg -q:v 3 -id3v2_version 3 \
  -metadata title="Down the Rabbit-Hole" -metadata album="$name" -metadata artist="Lewis Carroll" \
  -metadata album_artist="Lewis Carroll" -metadata composer="Kristen McQuillin" -metadata genre="Classics" \
  -metadata date="1865" -metadata publisher="LibriVox" \
  -metadata:s:v title="Album cover" -metadata:s:v comment="Cover (front)" -disposition:v attached_pic \
  "$out/$name/01 Down the Rabbit-Hole.mp3"
cp "$alice/alice.epub" "$out/$name/$name.epub"
cp "$alice/alice.sync.json" "$out/$name/$name.sync.json"

echo "Screenshot library ready in $out"
