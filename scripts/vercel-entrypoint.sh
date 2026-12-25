#!/bin/sh
set -eu
: "${MOVIEBOX_WEB_BASIC_PASSWORD:?Set MOVIEBOX_WEB_BASIC_PASSWORD in Vercel}"
export MOVIEBOX_WEB_BIND="0.0.0.0:${PORT:-80}"
exec /usr/local/bin/moviebox-web
