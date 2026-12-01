#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Writes inputs/storage_random/*.xml (gh:#2016): Source -> Storage -> Sink
# decks whose Storage buy policy uses the random active/dormant/size modes,
# with different <control><seed> values. Recipes and archetype list as
# inputs/storage/.
set -eu
cd "$(dirname "$0")"
D=inputs/storage_random
mkdir -p "$D"
# deck <case> <duration> <seed-or-empty> <facilities xml> <facility names>
deck() {
  local c=$1 dur=$2 seed=$3 facs=$4 names=$5 seedxml="" entries=""
  [ -n "$seed" ] && seedxml="<seed>$seed</seed>"
  for n in $names; do
    entries="$entries<entry><prototype>$n</prototype><number>1</number></entry>"
  done
  cat > "$D/$c.xml" <<EOF
<simulation>
  <control><duration>$dur</duration><startmonth>1</startmonth><startyear>2000</startyear>$seedxml</control>
  <archetypes><spec><lib>cycamore</lib><name>Source</name></spec><spec><lib>cycamore</lib><name>Sink</name></spec><spec><lib>cycamore</lib><name>Storage</name></spec><spec><lib>agents</lib><name>NullRegion</name></spec><spec><lib>agents</lib><name>NullInst</name></spec></archetypes>
$facs
  <region><name>R</name><config><NullRegion/></config>
    <institution><name>I</name><initialfacilitylist>$entries</initialfacilitylist><config><NullInst/></config></institution>
  </region>
  <recipe><name>A</name><basis>mass</basis><nuclide><id>U235</id><comp>0.04</comp></nuclide><nuclide><id>U238</id><comp>0.96</comp></nuclide></recipe>
</simulation>
EOF
}
src() { echo "  <facility><name>S</name><config><Source><outcommod>u</outcommod><outrecipe>A</outrecipe><throughput>$1</throughput></Source></config></facility>"; }
snk() { echo "  <facility><name>K</name><config><Sink><in_commods><val>s</val></in_commods><capacity>$1</capacity></Sink></config></facility>"; }
sto() { echo "  <facility><name>${2:-T}</name><config><Storage><in_commods><val>u</val></in_commods><out_commods><val>s</val></out_commods>$1</Storage></config></facility>"; }
three() { deck "$1" "$2" "$3" "$(src "$4")
$(sto "$5")
$(snk "$6")" "S T K"; }

SZU='<buying_size_type>Uniform</buying_size_type><buying_size_min>0.2</buying_size_min><buying_size_max>0.9</buying_size_max><max_inv_size>30</max_inv_size>'
three r01_size_uniform 30 "" 100 "$SZU" 4
three r02_size_uniform_seed42 30 42 100 "$SZU" 4
three r03_size_normal 30 7 100 '<buying_size_type>Normal</buying_size_type><buying_size_mean>0.5</buying_size_mean><buying_size_stddev>0.2</buying_size_stddev><max_inv_size>30</max_inv_size>' 4
three r04_size_normal_bounds_negseed 30 -5 100 '<buying_size_type>Normal</buying_size_type><buying_size_mean>0.6</buying_size_mean><buying_size_stddev>0.3</buying_size_stddev><buying_size_min>0.3</buying_size_min><buying_size_max>0.8</buying_size_max><max_inv_size>30</max_inv_size>' 4
three r05_active_uniform 30 123 4 '<active_buying_frequency_type>Uniform</active_buying_frequency_type><active_buying_min>1</active_buying_min><active_buying_max>4</active_buying_max><dormant_buying_frequency_type>Fixed</dormant_buying_frequency_type><dormant_buying_val>2</dormant_buying_val>' 100
three r06_dormant_uniform 30 99 4 '<active_buying_frequency_type>Fixed</active_buying_frequency_type><active_buying_val>3</active_buying_val><dormant_buying_frequency_type>Uniform</dormant_buying_frequency_type><dormant_buying_min>0</dormant_buying_min><dormant_buying_max>3</dormant_buying_max>' 100
three r07_active_normal 30 2024 4 '<active_buying_frequency_type>Normal</active_buying_frequency_type><active_buying_mean>3</active_buying_mean><active_buying_stddev>1</active_buying_stddev><dormant_buying_frequency_type>Fixed</dormant_buying_frequency_type><dormant_buying_val>1</dormant_buying_val>' 100
three r08_dormant_normal 30 31337 4 '<active_buying_frequency_type>Fixed</active_buying_frequency_type><active_buying_val>2</active_buying_val><dormant_buying_frequency_type>Normal</dormant_buying_frequency_type><dormant_buying_mean>2</dormant_buying_mean><dormant_buying_stddev>1.5</dormant_buying_stddev>' 100
three r09_active_binomial 30 5 4 '<active_buying_frequency_type>Binomial</active_buying_frequency_type><active_buying_end_probability>0.3</active_buying_end_probability><dormant_buying_frequency_type>Fixed</dormant_buying_frequency_type><dormant_buying_val>2</dormant_buying_val>' 100
three r10_dormant_binomial 30 6 4 '<active_buying_frequency_type>Fixed</active_buying_frequency_type><active_buying_val>2</active_buying_val><dormant_buying_frequency_type>Binomial</dormant_buying_frequency_type><dormant_buying_end_probability>0.5</dormant_buying_end_probability>' 100
three r11_active_disruption 30 8 4 '<active_buying_frequency_type>FixedWithDisruption</active_buying_frequency_type><active_buying_val>4</active_buying_val><active_buying_disruption>1</active_buying_disruption><active_buying_disruption_probability>0.4</active_buying_disruption_probability><dormant_buying_frequency_type>Fixed</dormant_buying_frequency_type><dormant_buying_val>2</dormant_buying_val>' 100
three r12_dormant_disruption 30 9 4 '<active_buying_frequency_type>Fixed</active_buying_frequency_type><active_buying_val>3</active_buying_val><dormant_buying_frequency_type>FixedWithDisruption</dormant_buying_frequency_type><dormant_buying_val>1</dormant_buying_val><dormant_buying_disruption>5</dormant_buying_disruption><dormant_buying_disruption_probability>0.3</dormant_buying_disruption_probability>' 100
three r13_all_random 40 2147483647 100 '<active_buying_frequency_type>Uniform</active_buying_frequency_type><active_buying_min>1</active_buying_min><active_buying_max>5</active_buying_max><dormant_buying_frequency_type>Normal</dormant_buying_frequency_type><dormant_buying_mean>2</dormant_buying_mean><dormant_buying_stddev>1</dormant_buying_stddev><buying_size_type>Uniform</buying_size_type><buying_size_min>0.1</buying_size_min><buying_size_max>1.0</buying_size_max><max_inv_size>30</max_inv_size>' 4
three r14_cumulative_dormant_uniform 30 11 4 '<cumulative_cap>10</cumulative_cap><active_buying_frequency_type>Uniform</active_buying_frequency_type><active_buying_min>1</active_buying_min><active_buying_max>5</active_buying_max><dormant_buying_frequency_type>Uniform</dormant_buying_frequency_type><dormant_buying_min>1</dormant_buying_min><dormant_buying_max>3</dormant_buying_max>' 100
three r15_cumulative_dormant_binomial 30 12 4 '<cumulative_cap>10</cumulative_cap><dormant_buying_frequency_type>Binomial</dormant_buying_frequency_type><dormant_buying_end_probability>0.4</dormant_buying_end_probability>' 100
three r16_active_binomial_p1 20 13 4 '<active_buying_frequency_type>Binomial</active_buying_frequency_type><active_buying_end_probability>1</active_buying_end_probability><dormant_buying_frequency_type>Fixed</dormant_buying_frequency_type><dormant_buying_val>2</dormant_buying_val>' 100
deck r17_two_random_storages 30 77 "$(src 10)
$(sto "$SZU" T1)
$(sto "$SZU" T2)
$(snk 6)" "S T1 T2 K"
three r18_size_uniform_default_seed_explicit 30 20160212 100 "$SZU" 4
ls "$D" | wc -l
