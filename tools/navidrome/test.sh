#!/usr/bin/env bash
# Runs the tests of rove-subsonic that need a real server against Navidrome in a container. Needs Docker.
# The music is generated, the account exists only in the container, and both are deleted at the end.
set -euo pipefail

image="deluan/navidrome:0.66.0@sha256:3df0fca81d2b81d3ccff31ab654dff091f87925aaf88ff1724fc4a6baed2e04f"
port="${ROVE_NAVIDROME_PORT:-4599}"
name="rove-navidrome-$$"
password="canary-$RANDOM$RANDOM"
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
work="$(mktemp -d)"
mkdir "$work/music" "$work/data"

clean() {
  docker rm --force "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap clean EXIT

# song <file> <codec> <title> <artist> <album> <track>
song() {
  docker run --rm --user "$(id -u):$(id -g)" --volume "$work/music:/music" --entrypoint ffmpeg "$image" \
    -v error -f lavfi -i "sine=frequency=$((300 + $6 * 50)):duration=3" -c:a "$2" \
    -metadata title="$3" -metadata artist="$4" -metadata album="$5" -metadata album_artist="$4" \
    -metadata track="$6" -metadata date=2019 -metadata genre=Electronic \
    -metadata lyrics="[00:00.50]Line of $3"$'\n'"[00:01.50]And another" "/music/$1"
}
song 1.flac flac "First Light" "Mara Voss" "Night Drive" 1
song 2.flac flac "Exit 9" "Mara Voss" "Night Drive" 2
song 3.mp3 libmp3lame "Ünï 曲 & more" "Kōji" "B Sides" 1
song 4.opus libopus "Slow" "Kōji" "B Sides" 2
docker run --rm --user "$(id -u):$(id -g)" --volume "$work/music:/music" --entrypoint ffmpeg "$image" \
  -v error -f lavfi -i "color=red:size=300x300" -frames:v 1 /music/cover.jpg

docker run --detach --name "$name" --user "$(id -u):$(id -g)" --publish "127.0.0.1:$port:4533" \
  --volume "$work/music:/music:ro" --volume "$work/data:/data" \
  --env ND_DEVAUTOCREATEADMINPASSWORD="$password" --env ND_ENABLEINSIGHTSCOLLECTOR=false \
  --env ND_ENABLEEXTERNALSERVICES=false "$image" >/dev/null

# Ready once the first scan has found the four songs.
status="http://127.0.0.1:$port/rest/getScanStatus.view?v=1.13.0&c=Rove&f=json&u=admin&p=$password"
for _ in $(seq 60); do
  if curl --silent "$status" | grep -q '"scanning":false,"count":4,'; then
    ready=yes
    break
  fi
  sleep 1
done
if [[ "${ready:-}" != yes ]]; then
  docker logs "$name" 2>&1 | grep -v password= >&2
  echo "Navidrome did not read the music in time" >&2
  exit 1
fi

export ROVE_NAVIDROME_URL="http://127.0.0.1:$port" ROVE_NAVIDROME_USER=admin ROVE_NAVIDROME_PASSWORD="$password"
cargo test --locked -p rove-subsonic --test navidrome -- --ignored | tee "$work/tests.txt"
# A filter that matches nothing also succeeds.
grep -q '2 passed' "$work/tests.txt"
cargo test --locked -p rove-app --test navidrome -- --ignored | tee "$work/tests.txt"
grep -q '1 passed' "$work/tests.txt"
