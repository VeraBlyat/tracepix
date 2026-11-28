#!/bin/bash
# usage: batch.sh <file-with-lines: name|config|--set a=b --set c=d>
cd /c/Users/vera/Documents/PaginaMarie/tracepix/lab
while IFS='|' read -r name cfg sets; do
  [ -z "$name" ] && continue
  [[ "$name" == \#* ]] && continue
  echo "== $name"
  eval node pipeline.mjs "configs/$cfg" --name "$name" $sets 2>&1 | tail -1
done < "$1"
