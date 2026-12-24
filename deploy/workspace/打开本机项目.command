#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
project=$(/usr/bin/osascript -e 'POSIX path of (choose folder with prompt "选择有独立 .git 目录的项目。只登记这个目录，点击读取后才核对版本。")')
exec ./ClusterPilot.command --local "${project%/}"
