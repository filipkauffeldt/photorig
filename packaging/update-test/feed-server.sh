# Sourced by the update tests. start_feed_server serves a feed folder on 127.0.0.1 until the
# sourcing script exits, and exports the PHOTORIG_TEST_UPDATES value for it.

start_feed_server() {
  local folder="$1"
  local running_version="$2"
  local public_key_file="$3"
  local manifest="${4:-latest.json}"
  local port="${FEED_PORT:-8765}"
  local helpers
  helpers="$(dirname "${BASH_SOURCE[0]}")"
  "$helpers/python.sh" -m http.server "$port" --bind 127.0.0.1 --directory "$folder" \
    >"$folder/../feed-server.log" 2>&1 &
  feed_server=$!
  trap 'kill "$feed_server" 2>/dev/null || true' EXIT
  for _ in $(seq 30); do
    if curl -fsS "http://127.0.0.1:$port/$manifest" >/dev/null 2>&1; then
      PHOTORIG_TEST_UPDATES="http://127.0.0.1:$port/$manifest,$running_version,$(tr -d '\r\n' <"$public_key_file")"
      export PHOTORIG_TEST_UPDATES
      return 0
    fi
    sleep 1
  done
  echo "The feed server did not start:" >&2
  cat "$folder/../feed-server.log" >&2
  return 1
}
