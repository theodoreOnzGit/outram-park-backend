#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Writes the Enrichment differential decks, inputs/enrichment/*.xml (gh:#2007).
# Usage: make_enrichment_inputs.sh   (run from anywhere; writes beside itself)
# The case list and what each one exercises is in enrichment.md.
set -eu
cd "$(dirname "$0")"
O=inputs/enrichment
mkdir -p "$O"
RECIPES='  <recipe><name>natu</name><basis>mass</basis><nuclide><id>U235</id><comp>0.00711</comp></nuclide><nuclide><id>U238</id><comp>0.99289</comp></nuclide></recipe>
  <recipe><name>natu_a</name><basis>atom</basis><nuclide><id>U235</id><comp>0.0072</comp></nuclide><nuclide><id>U238</id><comp>0.9928</comp></nuclide></recipe>
  <recipe><name>sen</name><basis>mass</basis><nuclide><id>U235</id><comp>0.009</comp></nuclide><nuclide><id>U238</id><comp>0.991</comp></nuclide></recipe>
  <recipe><name>u238</name><basis>mass</basis><nuclide><id>U238</id><comp>1</comp></nuclide></recipe>
  <recipe><name>natox</name><basis>mass</basis><nuclide><id>U234</id><comp>0.000047</comp></nuclide><nuclide><id>U235</id><comp>0.00626</comp></nuclide><nuclide><id>U238</id><comp>0.8752</comp></nuclide><nuclide><id>O16</id><comp>0.118493</comp></nuclide></recipe>
  <recipe><name>dep3</name><basis>mass</basis><nuclide><id>U235</id><comp>0.003</comp></nuclide><nuclide><id>U238</id><comp>0.997</comp></nuclide></recipe>
  <recipe><name>leu45</name><basis>mass</basis><nuclide><id>U235</id><comp>0.045</comp></nuclide><nuclide><id>U238</id><comp>0.955</comp></nuclide></recipe>
  <recipe><name>leu50</name><basis>mass</basis><nuclide><id>U235</id><comp>0.05</comp></nuclide><nuclide><id>U238</id><comp>0.95</comp></nuclide></recipe>
  <recipe><name>leu3a</name><basis>atom</basis><nuclide><id>U235</id><comp>0.03</comp></nuclide><nuclide><id>U238</id><comp>0.97</comp></nuclide></recipe>
  <recipe><name>leu4a</name><basis>atom</basis><nuclide><id>U235</id><comp>0.04</comp></nuclide><nuclide><id>U238</id><comp>0.96</comp></nuclide></recipe>
  <recipe><name>heu10</name><basis>mass</basis><nuclide><id>U235</id><comp>0.10</comp></nuclide><nuclide><id>U238</id><comp>0.90</comp></nuclide></recipe>
  <recipe><name>heu20</name><basis>mass</basis><nuclide><id>U235</id><comp>0.20</comp></nuclide><nuclide><id>U238</id><comp>0.80</comp></nuclide></recipe>
  <recipe><name>low2</name><basis>mass</basis><nuclide><id>U235</id><comp>0.002</comp></nuclide><nuclide><id>U238</id><comp>0.998</comp></nuclide></recipe>'

# deck NAME DURATION FACILITY_XML "PROTOTYPES IN ENTRY ORDER"
deck() {
  local name=$1 dur=$2 facs=$3 entries=$4 e=""
  for p in $entries; do
    e="$e      <entry><prototype>$p</prototype><number>1</number></entry>
"
  done
  cat > "$O/$name.xml" <<X
<simulation>
  <control><duration>$dur</duration><startmonth>1</startmonth><startyear>2000</startyear></control>
  <archetypes>
    <spec><lib>cycamore</lib><name>Source</name></spec>
    <spec><lib>cycamore</lib><name>Sink</name></spec>
    <spec><lib>cycamore</lib><name>Enrichment</name></spec>
    <spec><lib>agents</lib><name>NullRegion</name></spec>
    <spec><lib>agents</lib><name>NullInst</name></spec>
  </archetypes>
$facs
  <region><name>R</name><config><NullRegion/></config>
    <institution><name>I</name><initialfacilitylist>
$e    </initialfacilitylist><config><NullInst/></config></institution>
  </region>
$RECIPES
</simulation>
X
}
# src NAME COMMOD RECIPE|- THROUGHPUT INVENTORY|-
src() {
  local r="" i=""
  [ "$3" != - ] && r="<outrecipe>$3</outrecipe>"
  [ "$5" != - ] && i="<inventory_size>$5</inventory_size>"
  echo "  <facility><name>$1</name><config><Source><outcommod>$2</outcommod>$r<throughput>$4</throughput>$i</Source></config></facility>"
}
# snk NAME COMMOD RECIPE|- CAPACITY MAXINV|-
snk() {
  local r="" i=""
  [ "$3" != - ] && r="<recipe_name>$3</recipe_name>"
  [ "$5" != - ] && i="<max_inv_size>$5</max_inv_size>"
  echo "  <facility><name>$1</name><config><Sink><in_commods><val>$2</val></in_commods>$r$i<capacity>$4</capacity></Sink></config></facility>"
}
# enr NAME "EXTRA XML" [FEED_COMMOD] [FEED_RECIPE] [PRODUCT_COMMOD] [TAILS_COMMOD]
enr() {
  echo "  <facility><name>$1</name><config><Enrichment><feed_commod>${3:-natu}</feed_commod><feed_recipe>${4:-natu}</feed_recipe><product_commod>${5:-leu}</product_commod><tails_commod>${6:-tails}</tails_commod>$2</Enrichment></config></facility>"
}

deck e01_basic 6 "$(src S natu natu 1000 -)
$(enr E '')
$(snk K leu leu45 50 -)" "S E K"
deck e02_swu_limited 6 "$(src S natu natu 1000 -)
$(enr E '<swu_capacity>200</swu_capacity>')
$(snk K leu leu45 50 -)" "S E K"
deck e03_feed_inventory_cap 6 "$(src S natu natu 1000 -)
$(enr E '<max_feed_inventory>300</max_feed_inventory>')
$(snk K leu leu45 100 -)" "S E K"
deck e04_initial_feed_only 6 "$(enr E '<initial_feed>1000</initial_feed>')
$(snk K leu leu45 30 -)" "E K"
deck e05_tails_trade 6 "$(src S natu natu 1000 -)
$(enr E '<tails_assay>0.0025</tails_assay><initial_tails>500</initial_tails>')
$(snk K leu leu45 50 -)
$(snk T tails - 1000 -)" "S E K T"
deck e06_max_enrich 4 "$(src S natu natu 2000 -)
$(enr E '<max_enrich>0.05</max_enrich>')
$(snk K45 leu leu45 20 -)
$(snk K50 leu leu50 20 -)
$(snk K10 leu heu10 20 -)" "S E K45 K50 K10"
deck e07_multi_requesters_swu 6 "$(src S natu natu 5000 -)
$(enr E '<swu_capacity>500</swu_capacity>')
$(snk K3 leu leu3a 40 -)
$(snk K45 leu leu45 40 -)
$(snk K20 leu heu20 40 -)" "S E K3 K45 K20"
deck e08_order_prefs_on 6 "$(src Snat natu natu 100 -)
$(src Shi natu sen 100 -)
$(src S238 natu u238 100 -)
$(enr E '<max_feed_inventory>150</max_feed_inventory>')
$(snk K leu leu45 5 -)" "Snat Shi S238 E K"
deck e09_order_prefs_off 6 "$(src Snat natu natu 100 -)
$(src Shi natu sen 100 -)
$(src S238 natu u238 20 -)
$(enr E '<max_feed_inventory>150</max_feed_inventory><order_prefs>0</order_prefs>')
$(snk K leu leu45 5 -)" "Snat Shi S238 E K"
deck e10_oxide_feed 6 "$(src S natu natox 1000 -)
$(enr E '' natu natox)
$(snk K leu leu45 20 -)
$(snk T tails - 1000 -)" "S E K T"
deck e11_chain_two_stage 8 "$(src S natu natu 1000 -)
$(enr E1 '' natu natu leu dep1)
$(enr E2 '<tails_assay>0.001</tails_assay>' dep1 dep3 rnat dep2)
$(snk K leu leu45 40 -)
$(snk KR rnat natu 100 -)
$(snk T dep2 - 1000 -)" "S E1 E2 K KR T"
deck e12_two_enrichers 6 "$(src S natu natu 2000 -)
$(enr EA '<swu_capacity>100</swu_capacity>')
$(enr EB '<swu_capacity>300</swu_capacity><initial_feed>3000</initial_feed>')
$(snk K leu leu45 60 -)" "S EA EB K"
deck e13_invalid_requests 4 "$(src S natu natu 1000 -)
$(enr E '')
$(snk KB leu - 10 -)
$(snk KL leu low2 10 -)
$(snk KT tails - 10 -)" "S E KB KL KT"
deck e14_source_throughput_limited 8 "$(src S natu natu 200 -)
$(enr E '')
$(snk K leu leu45 100 -)" "S E K"
deck e15_atom_basis 6 "$(src S natu natu_a 1000 -)
$(enr E '<tails_assay>0.002</tails_assay>' natu natu_a)
$(snk K leu leu4a 25 -)" "S E K"
deck e16_partial_tails 6 "$(src S natu natu 1000 -)
$(enr E '')
$(snk K leu leu45 10 -)
$(snk T tails - 7.3 30)" "S E K T"
ls "$O"
