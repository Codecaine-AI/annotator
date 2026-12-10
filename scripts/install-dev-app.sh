#!/usr/bin/env bash
# Installs Parley Dev.app (~/Applications, ai.codecaine.parley.dev) beside the live app.
set -euo pipefail
exec "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/install-app.sh" --dev "$@"
