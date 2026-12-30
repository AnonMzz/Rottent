#!/bin/bash
# A silent, multilingual MKV with a nontrivial index. Test data only.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=target/native/tracks
mkdir -p "$dest"
printf '1\n00:00:00,000 --> 00:01:00,000\nSous-titres français\n' >"$dest/fr.srt"
printf '1\n00:00:00,000 --> 00:01:00,000\nEnglish subtitles\n' >"$dest/en.srt"
# At 256 px wide this aspect ratio would round to an odd thumbnail
# height. Keep a black lower edge to catch chroma padding in the preview.
"${FFMPEG:-ffmpeg}" -nostdin -loglevel error -y \
  -f lavfi -i "testsrc2=size=1280x544:rate=24:duration=60,drawbox=y=432:h=112:w=iw:c=black:t=fill" \
  -f lavfi -i "anullsrc=r=48000:cl=stereo:d=60" \
  -i "$dest/fr.srt" -i "$dest/en.srt" -map 0:v -map 1:a -map 1:a -map 2:s -map 3:s \
  -metadata:s:a:0 language=fra -metadata:s:a:0 title="Français" \
  -metadata:s:a:1 language=eng -metadata:s:a:1 title="English" \
  -metadata:s:s:0 language=fra -metadata:s:s:0 title="Français" \
  -metadata:s:s:1 language=eng -metadata:s:s:1 title="English" \
  -disposition:a:0 default -disposition:s:0 0 -disposition:s:1 0 \
  -c:v libx264 -preset ultrafast -crf 18 -g 48 -c:a aac -c:s srt "$dest/multi.mkv"
# Optional macOS fixtures for hardware decoding and the software fallback.
if [[ -n ${ROTTENT_TEST_CODECS:-} ]]; then
  for codec in hevc vp9; do
    if [[ $codec == hevc ]]; then
      frame="color=c=0x284975:s=3840x2160:r=12:d=35,drawbox=y=1728:h=432:w=iw:c=black:t=fill,format=p010le"
      options=(-c:v hevc_videotoolbox -profile:v main10 -b:v 3M -g 24)
    else
      frame="color=c=0x284975:s=1280x720:r=15:d=35,drawbox=y=576:h=144:w=iw:c=black:t=fill"
      options=(-c:v libvpx-vp9 -cpu-used 8 -deadline realtime -g 30)
    fi
    "${FFMPEG:-ffmpeg}" -nostdin -loglevel error -y -f lavfi -i "$frame" \
      -i "$dest/multi.mkv" -map 0:v -map 1:a -map 1:s -disposition:s:0 0 -c copy "${options[@]}" -t 35 "$dest/$codec.mkv"
  done
fi
if [[ $(uname) == Darwin ]]; then
  export VLC_PLUGIN_PATH="${VLC_PLUGIN_PATH:-/Applications/VLC.app/Contents/MacOS/plugins}"
fi
cargo test --locked player::tests::switch_tracks -- --ignored --nocapture
cargo test --locked player::previews::tests::preview_is_available_before_first_hover -- --ignored --exact --nocapture
