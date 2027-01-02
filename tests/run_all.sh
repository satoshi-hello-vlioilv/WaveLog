#!/bin/bash
# WaveLog の網を回す
# ============================================================
# 使い方: tests/run_all.sh test_sccat   名前を並べるとそれだけ（ふだんはこれ）
#         tests/run_all.sh --changed    変更ファイルに関係するものだけ（§9.103）
#         tests/run_all.sh --pure       サーバーの要らない網だけ・並列（§9.337）
#         tests/run_all.sh --smoke      起動・一覧・スケジュール・測定を1本ずつ
#         tests/run_all.sh --net test_eslint [--update]   Rust の網を1本だけ直に（§9.814）
#         …… --list                     回さずに、選ばれる網のファイル名だけ出す
#         tests/run_all.sh              全部（**利用者が指示したときだけ**）
#
# 画面の網（.js）のサーバーは、毎回まっさらな置き場で起こす（§9.825・`tests/lib/server.sh`）。手元の `db/`・`config/` には触らない。
# 1本ごとに、出来たばかりの中身へ戻す。サーバーの要らない網（.rs）は、要るなら自分の1台を起こすので並べて回す。
#
# 環境変数: WAVELOG_NODE・WAVELOG_PLAYWRIGHT・WAVELOG_CHROMIUM（道具の置き場）、WAVELOG_TEST_LOGDIR（1本ごとの生ログを残す）、
#           WAVELOG_TEST_JOBS（並べる本数）、WAVELOG_NO_RETRY=1（落ちた画面の網を回し直さない）
# ============================================================
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
NODE="${WAVELOG_NODE:-/opt/node22/bin/node}"
export NODE_PATH="${NODE_PATH:-/opt/node22/lib/node_modules}"
. "$ROOT/tests/lib/server.sh"

# サーバーの要らない網。**まっさらな取得（DB も設定もサーバーも無い）で通る物だけ**——CI の1段目がそのまま確かめる
PURE_TESTS="test_accessmaster test_actimes test_actualmatch test_appupdate test_bladelog test_bladeparts test_bladerules test_bladeset test_boot test_boxactual test_browsers test_equipservers test_serverupdate \
test_cfgmaster test_changelog test_choicelink test_choiceusage test_cleanup test_colsave test_colscope test_columnlayout test_columnprefs \
test_crudroutes test_csslint test_dashapi test_dashperf test_datasource test_dbopen test_demomode test_demoswitch test_displayrule test_docindex \
test_doneflow test_donestops test_dskeylint test_eqmaster test_eqstd test_eslint test_faststart test_fieldreorder test_filterpreset test_filtersaved \
test_finishjoin test_formulaparity test_funclen test_globallint test_hintlint test_keepactual test_layers test_listprefs test_listread test_listtools \
test_loadorder test_localwork test_logs test_lotident test_mastershare test_modalwords test_modeguard test_opchoicewrite test_opdata test_opitemensure \
test_opitemlayout test_opitemwrite test_parity test_patchlint test_pcname test_peers test_pick test_planwrite test_presence test_printcore \
test_qjoin test_quietlint test_rawmaster test_rbcells test_rbmaster test_reckeep test_recshare test_recsplit test_recstore test_rneextract \
test_roleperm test_rollio test_rowstyle test_rustplan test_saferegex test_savechip test_schedisplay test_scload test_sclock test_scowner \
test_scsession test_scsnapread test_scwatch test_scwriteback test_scwritespeed test_shortcut test_sortpipe test_srcread test_startup test_stopmaster \
test_stopmin test_stoprule test_storage test_strictstart test_tablequery test_terminalstore test_tscheck test_waitlint test_workdate test_xlsxexport"
# 画面の網（編集モードで始める。要る網は自分で切り替える）と、スケジュールモードのまま回す網
EDIT_TESTS="test_dashboard test_dashsave test_dashsrc test_homenav test_demoui test_browserui test_equipserverui test_serverupdateui test_acinput test_aclayout test_stopcat test_stopsubui test_workable test_wkbg test_mcore \
test_burr test_ngcard test_ngdone test_designfix test_devdigits test_recvalues test_reclayout test_ctxfail test_msteps test_orphan test_localread test_splitread test_keepvalues test_recgap test_unreadsay test_unsurewords test_plainerror test_reckeepui test_reckeepview test_readword test_audit test_sub \
test_maint test_setpage test_nav test_navwords test_popmenu test_uiux test_histdel test_uisize test_master test_mmtable test_shift test_waiting \
test_listcache test_ttlcache test_flows test_dbequip test_course test_tolscale test_lateraljudge test_entermove test_qualitynote test_dimboth \
test_splashorder test_defect test_theme test_scale test_fit test_bootui test_density test_filter test_stopeq test_mmswitch test_mmequip test_mmloadfail test_listswitch test_listmiss test_lateanswer test_readfail test_eqkind test_eqfeature \
test_equse test_lfui test_measitems test_bootflash test_dsnav test_opui test_collayout test_colformat test_colrule test_colsort test_typescale \
test_lcpanel test_colmenu test_colpreset test_colsrcfx test_formula test_share test_recshareui test_recvisible test_reccopyui test_recresend test_syncstale test_importkeep test_overwrite test_receiveany test_burst test_countlock test_receiverefuse test_wrongdevice test_receiveoutside test_numtype test_numfield test_numrefuse test_livesave test_pressgauge test_presstabless test_timefield test_datefield test_clockskew test_ngcount test_blanksend test_deletespread \
test_demoisolate test_rppaper test_rpfresh test_rptree test_rprefit test_rpmetric test_rpbulk test_rpmiss test_masternews test_mastermerge test_listperf test_allrows test_logview test_logclean \
test_bootreport test_headbar test_gridhead test_reccols test_rpblocks test_rpprint test_rpdefect test_rptext test_rplayout test_rpsave test_rppack \
test_rpmaster test_filterio test_filteruser test_filteractive test_colio test_multidrag test_sortcustom test_filterkeep test_filterlock test_dsrestart \
test_qjoinui test_modalkeep test_opchoice test_recdel test_blockbuild test_rbmodal test_rbsample test_rlmaster test_oppad test_oplimit test_oprange \
test_opmother test_opunit test_opauto test_opformula test_opblank test_opinline test_opwidget test_mround test_colkeep test_eqscope test_coltint \
test_gridchild test_roll test_mmfold test_actuals test_opsheet test_rollload test_rollwipe test_eqsetup test_colscopeui test_storageui test_presenceui \
test_savechip test_rbcells test_rbcatalog test_changelogui test_opblanktint test_opparent test_choicelinkui test_roleui test_bladeui test_bladepick \
test_holdpick test_bladesets test_ringboard test_bladeboard test_screenprint test_partboards test_listbar test_lotdsplink test_terminal test_saveio \
test_recordlayout test_appupdateui test_releaseui test_smalltext test_planstrip test_listtoolsui test_filterbarui test_filtersavedui test_mmshell \
test_mmpane test_mmlist test_mmset test_mmboard test_mmunify test_equipgroupui test_screport test_startwork test_scsync test_sccat test_scbalance \
test_scbatch test_screorder test_scdndhold test_scperm test_scperf test_wkfast test_scsplit test_splitlive test_splitjudge test_listbarrows \
test_scprint test_scdrop test_scpick test_sccontent test_recperm test_sctimecols test_stopkeepui test_scinsert test_audittrail test_scstop \
test_stopflow test_stoppos test_scscrap test_scsubtotal test_sccolpanel test_schistui test_sctimes test_doneflowui test_sctimesedit test_scwarm test_scpending test_scboardbad \
test_scundecided test_fixedstart test_scwatchui test_scmiss test_sccomment test_scframe test_scrowstyle test_schistory test_scbar test_scsave test_scwho test_scmodecols \
test_wipgone test_lotcopy test_scfail test_feedback test_scdragscroll test_srcsync test_plandup test_lotequip test_lotscan test_scinsertpos \
test_scscrollkeep test_defectlink test_appquit test_strictmode test_strictreorder test_stoprules test_stoprulemaster"
SCHEDULE_TESTS="test_cols test_listmodal test_split_layout test_sccols"
SMOKE_TESTS="test_bootui test_flows test_sccat test_mcore"

ONLY=""; LIST=""
for a in "$@"; do [ "$a" = "--list" ] && LIST=1; done
case "$1" in
  --net) shift; build_nets; exec "$NETS" "$@" ;;
  --pure) shift; ONLY=pure; set -- $PURE_TESTS ;;
  --smoke) shift; set -- $SMOKE_TESTS "$@" ;;
  --changed)
    shift
    build_nets; PICKED="$("$NETS" --pick "$@")"
    if [ -z "$PICKED" ]; then echo "変更が広い（または対応表に無いファイル）ため、全件を実行します"; else echo "変更に関係する網だけ回します: $PICKED"; fi
    set -- $PICKED ;;
esac

# 名前（拡張子は省ける）から選ぶ。何も無ければ全部。一覧に無い名前は、黙って飛ばさず止める
ALL_TESTS="$PURE_TESTS $EDIT_TESTS $SCHEDULE_TESTS"
SELECT=" "; for s in "$@"; do [ "$s" = "--list" ] || SELECT="$SELECT${s%.*} "; done
for s in $SELECT; do
  case " $(echo $ALL_TESTS) " in *" $s "*) ;; *) echo "FATAL: $s という網は一覧にありません" >&2; exit 2 ;; esac
done
pick(){ for t in "$@"; do case "$SELECT" in " "|*" $t "*) echo "$t" ;; esac; done; }
PURE="$(pick $PURE_TESTS)"; EDIT="$(pick $EDIT_TESTS)"; SCHED="$(pick $SCHEDULE_TESTS)"
# サーバーの要らない網だけ（同じ名前の画面の網が在っても選ばない）
[ "$ONLY" = "pure" ] && { EDIT=""; SCHED=""; }
[ -n "$LIST" ] && { for t in $PURE; do echo "$t.rs"; done; for t in $EDIT $SCHED; do echo "$t.js"; done; exit 0; }

T_START=$(date +%s)
TOT=0; NG=0; RETRY=""; TIMES=""
WL_TMP="$(mktemp -d)"; export WL_TMP
trap 'reap_browsers; stop_server; release_lock; rm -rf "$WL_TMP"' EXIT
# 止める合図では止まる（§9.550。後片付けは EXIT の1回だけ）
trap 'exit 130' INT; trap 'exit 143' TERM
build_nets

# 1本ぶんの結果（$1=名前 $2=生ログ $3=終了コード $4=秒）を数えて出す。落ちていれば 1 を返す
report(){
  local p f bad
  p=$(grep -c '^ *PASS: ' "$2"); f=$(grep -c '^ *FAIL: ' "$2"); bad=$f
  # 途中で止まった本・1件も確かめていない本を「全部 PASS」と数えない（§9.200）。止まったかは字ではなく終了コードで見る
  [ "$f" -eq 0 ] && { [ "$3" -ne 0 ] || [ "$p" -eq 0 ]; } && bad=1
  TOT=$((TOT+p+f)); NG=$((NG+bad)); TIMES="$TIMES$4 $((p+f)) $1\n"
  printf '%-24s %3d PASS / %d FAIL  %4ds%s\n' "$1" "$p" "$f" "$4" "$([ "$bad" -gt "$f" ] && echo "  [FATAL exit $3]")"
  [ -n "$WAVELOG_TEST_LOGDIR" ] && cp "$2" "$WAVELOG_TEST_LOGDIR/$1.log"
  [ "$bad" -eq 0 ] && return 0
  why "$2"; return 1
}
# 落ちた所と、成り立たなかった待ち。通った行は先に除く（中の "lastError" を拾って、落ちた行を押し出した・§9.843）（値が合わないように見えて、待ちが時間切れだったことが多い）
why(){ grep -avE '^ *PASS: ' "$1" | grep -aE '^ *FAIL: |FATAL|panicked|Error' | head -4 | sed 's/^/      /'; grep -E '^WAIT-TIMEOUT' "$1" | head -3 | sed 's/^/      ↳ /'; }

# ---- サーバーの要らない網（並列） ----
if [ -n "$PURE" ]; then
  JOBS="${WAVELOG_TEST_JOBS:-8}"
  echo "--- サーバーの要らない網（並列 $JOBS） ---"
  build_serve
  export NETS
  printf '%s\n' $PURE | xargs -P "$JOBS" -I@ bash -c \
    't0=$(date +%s); timeout 300 "$NETS" @ >"$WL_TMP/@.log" 2>&1; echo "$? $(( $(date +%s) - t0 ))" >"$WL_TMP/@.rc"'
  RAN=0
  for t in $PURE; do
    [ -f "$WL_TMP/$t.rc" ] || continue
    RAN=$((RAN+1)); read -r rc sec <"$WL_TMP/$t.rc"
    report "$t.rs" "$WL_TMP/$t.log" "$rc" "$sec"
  done
  # 1本も回っていないのに緑を出さない（§9.200）
  N=$(printf '%s\n' $PURE | wc -l)
  [ "$RAN" -eq "$N" ] || { echo "FATAL: $N 本のうち $RAN 本しか回っていません"; NG=$((NG+1)); }
fi

# ---- 画面の網（1台のサーバーで1本ずつ） ----
page(){   # $1=名前 $2=始めのモード $3=生ログ
  reset_home "$2"
  "$NODE" "$1.js" >"$3" 2>&1; local rc=$?
  reap_browsers; return $rc
}
if [ -n "$EDIT$SCHED" ]; then
  echo "--- 画面の網 ---"
  take_lock; build_serve; fresh_home
  for t in $EDIT -- $SCHED; do
    [ "$t" = "--" ] && continue
    m=edit; case " $(echo $SCHEDULE_TESTS) " in *" $t "*) m=schedule ;; esac
    t0=$(date +%s); page "$t" "$m" "$WL_TMP/$t.log"; rc=$?
    report "$t.js" "$WL_TMP/$t.log" "$rc" $(( $(date +%s) - t0 )) || RETRY="$RETRY$t:$m "
  done
fi

# 落ちた本は、開き直したサーバーで2回ずつ回して「必ず落ちる」と「落ちたり落ちなかったり」を分ける（§9.356・§9.360）
if [ -n "$RETRY" ] && [ -z "$WAVELOG_NO_RETRY" ]; then
  echo; echo "-- 落ちた本を単独で2回ずつ回し直す --"
  for x in $RETRY; do
    t="${x%:*}"; n=0
    for _ in 1 2; do
      restart_server || break
      page "$t" "${x#*:}" "$WL_TMP/again" || { n=$((n+1)); cp "$WL_TMP/again" "$WL_TMP/last"; }
    done
    case $n in
      2) printf '   %-24s 単独でも必ず落ちる（本物）\n' "$t"; why "$WL_TMP/last" ;;
      1) printf '   %-24s 単独でも落ちたり落ちなかったり（網かレースを直す）\n' "$t"; why "$WL_TMP/last" ;;
      0) printf '   %-24s 単独では緑（前の本の後か、混んでいるときにだけ落ちる。待つ条件を疑う）\n' "$t" ;;
    esac
  done
fi

echo; echo "-- 時間のかかった網（上位10） --"
printf '%b' "$TIMES" | sort -rn | head -10 | while read -r sec n name; do printf '   %4ds  %3d件  %s\n' "$sec" "$n" "$name"; done
echo
echo "=================================================="
echo "  合計 $((TOT-NG))/$TOT PASS  (FAIL/FATAL: $NG)  所要 $(( $(date +%s) - T_START ))秒"
echo "=================================================="
[ "$NG" -eq 0 ]
