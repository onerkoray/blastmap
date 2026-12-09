#!/usr/bin/env sh
# Downloads the latest Tranco list (by permanent id) and the iptoasn table
# into DIR, and prints the ids to pass to `blastmap measure`.
set -eu
dir=${1:-data}
mkdir -p "$dir"
id=$(curl -fsSL https://tranco-list.eu/top-1m-id)
curl -fsSL -o "$dir/tranco.zip" "https://tranco-list.eu/download_daily/$id"
python3 -c "import sys,zipfile;z=zipfile.ZipFile(sys.argv[1]);open(sys.argv[2],'wb').write(z.read(z.namelist()[0]))" \
  "$dir/tranco.zip" "$dir/tranco.csv"
rm "$dir/tranco.zip"
curl -fsSL -o "$dir/ip2asn-combined.tsv.gz" https://iptoasn.com/data/ip2asn-combined.tsv.gz
asn_date=$(curl -fsSI https://iptoasn.com/data/ip2asn-combined.tsv.gz | awk -F': ' 'tolower($1)=="last-modified"{print $2}' | tr -d '\r')
asn_day=$(date -u -d "$asn_date" +%F 2>/dev/null || date -u +%F)
echo "list_id=tranco:$id"
echo "asn_id=iptoasn:$asn_day"
