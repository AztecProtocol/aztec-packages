#!/usr/bin/env bash
# Aztec monitoring installer — self-hosted Prometheus/Grafana/Alertmanager + Telegram.
# Runs on the Aztec node (metrics setup) or a monitoring machine (dashboard/alerts).

# ---- portability layer ----
OS="other"
case "$(uname -s 2>/dev/null || echo other)" in
  Linux)  OS="linux" ;;
  Darwin) OS="macos" ;;
esac

lower() { printf '%s' "$1" | tr '[:upper:]' '[:lower:]'; }

# sed_inplace <expr> <file> — portable in-place edit (BSD & GNU) via temp file.
sed_inplace() {
  local _si_expr="$1" _si_file="$2" _si_tmp="${2}.sitmp.$$"
  sed "$_si_expr" "$_si_file" > "$_si_tmp" && mv "$_si_tmp" "$_si_file" || { rm -f "$_si_tmp"; return 1; }
}

# readlink_f <path> — portable "resolve to absolute" (no GNU readlink -f).
readlink_f() {
  ( cd "$(dirname "$1")" 2>/dev/null && printf '%s/%s\n' "$(pwd)" "$(basename "$1")" )
}

c_red()   { printf '\033[31m%s\033[0m\n' "$*"; }
c_green() { printf '\033[32m%s\033[0m\n' "$*"; }
c_yellow(){ printf '\033[33m%s\033[0m\n' "$*"; }
info()    { printf '%s\n' "$*"; }

# color only when stdout is a TTY and not explicitly disabled
if [ -t 1 ] && [ "${NO_COLOR:-}" != "1" ]; then
  _C_RESET="$(printf '\033[0m')"; _C_BOLD="$(printf '\033[1m')"; _C_CYAN="$(printf '\033[36m')"; _C_DIM="$(printf '\033[2m')"
else
  _C_RESET=""; _C_BOLD=""; _C_CYAN=""; _C_DIM=""
fi

# header — a bold, cyan section header (honors the TTY color guard; plain when piped).
header() { printf '%s%s%s\n' "${_C_BOLD}${_C_CYAN}" "$*" "${_C_RESET}"; }

# primary_ip — best-effort LAN/primary IP of this machine (Linux + macOS). Empty if unknown.
primary_ip() {
  _ip=""
  if command -v ip >/dev/null 2>&1; then
    _ip="$(ip route get 1.1.1.1 2>/dev/null | grep -oE 'src [0-9.]+' | awk '{print $2}' | head -1)"
  fi
  if [ -z "$_ip" ] && command -v hostname >/dev/null 2>&1; then
    _ip="$(hostname -I 2>/dev/null | awk '{print $1}')"   # Linux
  fi
  if [ -z "$_ip" ] && command -v ipconfig >/dev/null 2>&1; then
    _ip="$(ipconfig getifaddr en0 2>/dev/null)"           # macOS
  fi
  printf '%s' "$_ip"
}

# ---- state ----
STATE_DIR="${STATE_DIR:-$HOME/.aztec-monitoring}"
STATE_FILE="${STATE_FILE:-$STATE_DIR/state.env}"

state_load() {
  [ -f "$STATE_FILE" ] || return 0
  local _line _k _v
  while IFS= read -r _line || [ -n "$_line" ]; do
    case "$_line" in
      ''|'#'*) continue ;;               # skip blanks and comments
      *=*) : ;;                          # must look like KEY=VALUE
      *) continue ;;
    esac
    _k=${_line%%=*}                       # everything before first =
    _v=${_line#*=}                        # everything after first =
    # only accept plausible env-var key names (no metachars); ignore junk lines
    case "$_k" in
      [A-Za-z_]*) : ;;
      *) continue ;;
    esac
    export "${_k}=${_v}"
  done < "$STATE_FILE"
}

# state_set KEY VALUE — write/replace KEY=VALUE, no duplicates. Never store secrets here.
state_set() {
  local _sk="$1" _sv="$2"
  mkdir -p "$STATE_DIR"; chmod 700 "$STATE_DIR" 2>/dev/null || true
  touch "$STATE_FILE"
  if grep -q "^${_sk}=" "$STATE_FILE" 2>/dev/null; then
    # grep -v exits 1 when it removes the only line(s); don't let that skip the mv.
    grep -v "^${_sk}=" "$STATE_FILE" > "${STATE_FILE}.tmp.$$" || true
    mv "${STATE_FILE}.tmp.$$" "$STATE_FILE"
  fi
  printf '%s=%s\n' "$_sk" "$_sv" >> "$STATE_FILE"
  # export so the current process sees it immediately (no eval; safe for any value)
  export "${_sk}=${_sv}"
}

# state_unset KEY — remove KEY from the state file and the current environment.
state_unset() {
  local _uk="$1"
  if [ -f "$STATE_FILE" ] && grep -q "^${_uk}=" "$STATE_FILE" 2>/dev/null; then
    grep -v "^${_uk}=" "$STATE_FILE" > "${STATE_FILE}.tmp.$$" || true
    mv "${STATE_FILE}.tmp.$$" "$STATE_FILE"
  fi
  unset "$_uk" 2>/dev/null || true
}

# state_prune_if_empty — delete the state file + dir if no meaningful keys remain.
state_prune_if_empty() {
  [ -f "$STATE_FILE" ] || return 0
  # count lines that look like KEY=VALUE (ignore blanks and comments)
  if ! grep -qE '^[A-Za-z_][A-Za-z0-9_]*=' "$STATE_FILE" 2>/dev/null; then
    rm -f "$STATE_FILE"
    rmdir "$STATE_DIR" 2>/dev/null || true
  fi
}

# ---- node list (multi-node) ----
# MON_NODES format: nodes joined by ';', each node "endpoint|label" (label may be empty).
# ';' and '|' cannot occur in a host:port or a sanitized label ([A-Za-z0-9._-]), so
# splitting on them is unambiguous.

# nodes_load_string — prints the current MON_NODES ';'-joined string, migrating a
# legacy single-node state (NODE_ENDPOINT/MON_INSTANCE_NAME) if MON_NODES is unset.
nodes_load_string() {
  state_load
  if [ -z "${MON_NODES:-}" ] && [ -n "${NODE_ENDPOINT:-}" ]; then
    MON_NODES="${NODE_ENDPOINT}|${MON_INSTANCE_NAME:-}"
  fi
  printf '%s' "${MON_NODES:-}"
}

# node_list_print <nodes-string> — print a numbered list (label + endpoint).
# `read` drops a final line with no trailing newline, so the last (or only) node would
# be skipped; `|| [ -n "$_n" ]` keeps it (same pattern as state_load).
node_list_print() {
  _i=1
  printf '%s' "$1" | tr ';' '\n' | while IFS= read -r _n || [ -n "$_n" ]; do
    [ -z "$_n" ] && continue
    _ep="${_n%%|*}"; _lb="${_n#*|}"
    printf '  %s. %s   %s\n' "$_i" "${_lb:-<no label>}" "$_ep"
    _i=$((_i+1))
  done
}

# node_list_count <nodes-string> — print the number of nodes.
node_list_count() { printf '%s' "$1" | tr ';' '\n' | grep -c '.' ; }

# node_list_has_label <nodes-string> <label> — exit 0 if label already present.
node_list_has_label() {
  [ -z "$2" ] && return 1
  _oldifs="$IFS"; IFS=';'
  for _n in $1; do
    [ -z "$_n" ] && continue
    [ "${_n#*|}" = "$2" ] && { IFS="$_oldifs"; return 0; }
  done
  IFS="$_oldifs"; return 1
}

# node_list_has_endpoint <nodes-string> <endpoint> — return 0 if the endpoint is present.
node_list_has_endpoint() {
  _found=1; _oldifs="$IFS"; IFS=';'
  for _n in $1; do
    [ -z "$_n" ] && continue
    [ "${_n%%|*}" = "$2" ] && { _found=0; break; }
  done
  IFS="$_oldifs"; return $_found
}

# node_list_remove <nodes-string> <index> — print the list with the Nth node removed.
# IFS-for-loop split (no pipe, no subshell) so the built-up string survives.
node_list_remove() {
  _idx="$2"; _i=0; _out=""; _oldifs="$IFS"; IFS=';'
  for _n in $1; do
    [ -z "$_n" ] && continue
    _i=$((_i+1))
    [ "$_i" -eq "$_idx" ] && continue
    _out="${_out:+$_out;}$_n"
  done
  IFS="$_oldifs"; printf '%s' "$_out"
}

# node_list_append <nodes-string> <endpoint> <label> — print the list with a node appended.
node_list_append() {
  if [ -n "$1" ]; then
    printf '%s;%s|%s' "$1" "$2" "$3"
  else
    printf '%s|%s' "$2" "$3"
  fi
}


# ---- embedded artifacts (generated by build/embed.sh; do not edit by hand) ----
write_dashboard_json() { cat > "$1" <<'DASHBOARD_EOF'
{
  "annotations": {
    "list": [
      {
        "builtIn": 1,
        "datasource": {
          "type": "grafana",
          "uid": "-- Grafana --"
        },
        "enable": true,
        "hide": true,
        "iconColor": "rgba(0, 211, 255, 1)",
        "name": "Annotations & Alerts",
        "type": "dashboard"
      }
    ]
  },
  "description": "Operator-facing health dashboard for a self-hosted Aztec sequencer/validator node. Answers 'is my node OK, or what do I fix?' at a glance. Self-host against your own node. Verified against a live v6.2.0 node; needs node v6.0.0 or later. See https://docs.aztec.network/operate/operators/concepts/monitoring",
  "editable": true,
  "fiscalYearStartMonth": 0,
  "graphTooltip": 1,
  "links": [],
  "liveNow": false,
  "refresh": "30s",
  "schemaVersion": 39,
  "tags": [
    "aztec",
    "v6",
    "sequencer",
    "validator",
    "operator"
  ],
  "templating": {
    "list": [
      {
        "current": {},
        "datasource": {
          "type": "prometheus",
          "uid": "${DS_PROMETHEUS}"
        },
        "definition": "label_values(up{job=\"aztec-node\"}, instance)",
        "hide": 0,
        "includeAll": true,
        "label": "Node (instance)",
        "multi": true,
        "name": "instance",
        "options": [],
        "query": {
          "query": "label_values(up{job=\"aztec-node\"}, instance)",
          "refId": "StandardVariableQuery"
        },
        "refresh": 2,
        "regex": "",
        "sort": 1,
        "type": "query"
      },
      {
        "current": {},
        "datasource": {
          "type": "prometheus",
          "uid": "${DS_PROMETHEUS}"
        },
        "definition": "label_values(aztec_validator_attested_epoch_count, aztec_attester_address)",
        "hide": 0,
        "includeAll": true,
        "label": "Attester",
        "multi": true,
        "name": "attester",
        "options": [],
        "query": {
          "query": "label_values(aztec_validator_attested_epoch_count, aztec_attester_address)",
          "refId": "StandardVariableQuery"
        },
        "refresh": 2,
        "regex": "",
        "sort": 1,
        "type": "query"
      }
    ]
  },
  "time": {
    "from": "now-24h",
    "to": "now"
  },
  "timepicker": {},
  "timezone": "browser",
  "title": "Aztec Node — Operator Health",
  "uid": "aztec-v5-operator",
  "version": 1,
  "panels": [
    {
      "collapsed": false,
      "gridPos": {
        "h": 1,
        "w": 24,
        "x": 0,
        "y": 0
      },
      "id": 100,
      "title": "Sequencer Health",
      "type": "row",
      "panels": []
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Are all selected nodes up and reporting metrics? DOWN means that at least one is not. Select one node to find which. A stopped node shows DOWN about 5 minutes later if its metrics collector still runs.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "mappings": [
            {
              "type": "value",
              "options": {
                "0": {
                  "text": "DOWN",
                  "color": "red"
                },
                "1": {
                  "text": "UP",
                  "color": "green"
                }
              }
            }
          ],
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "red",
                "value": null
              },
              {
                "color": "green",
                "value": 1
              }
            ]
          },
          "unit": "none"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 0,
        "y": 1
      },
      "id": 1,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "min((up{job=\"aztec-node\", instance=~\"$instance\"} and on (instance) (nodejs_eventloop_delay_p90_nanoseconds or aztec_archiver_block_height)) or up{job=\"aztec-node\", instance=~\"$instance\"} * 0)",
          "refId": "A",
          "instant": true,
          "range": false
        }
      ],
      "title": "Node up",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Attestation duty outcome over the last hour. ATTESTED: at least one successful attestation. NO DUTIES: no committee slots fell to this node this hour — the normal state at mainnet cadence, not a problem. MISSING DUTIES: the node was on the committee and failed to attest for a node-side reason (same filter as the AztecFailedAttestations alert); investigate. Being ejected or never selected is not visible in node metrics — watch the Attester participation rate panel for long-term trends.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "mappings": [
            {
              "type": "value",
              "options": {
                "-1": {
                  "text": "MISSING DUTIES",
                  "color": "red",
                  "index": 0
                },
                "0": {
                  "text": "NO DUTIES",
                  "color": "text",
                  "index": 1
                },
                "1": {
                  "text": "ATTESTED",
                  "color": "green",
                  "index": 2
                }
              }
            }
          ],
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "text",
                "value": null
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 4,
        "y": 1
      },
      "id": 2,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "clamp_min(((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1d] offset 1h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1d] offset 1h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1d] offset 1h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1d] offset 1h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_success_count{instance=~\"$instance\"}[1d] offset 1h)))) or vector(0)) > bool 0) - 2*((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1d] offset 1h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1d] offset 1h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1d] offset 1h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1d] offset 1h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[1d] offset 1h)))) or vector(0)) > bool 0), -1)",
          "refId": "A"
        }
      ],
      "title": "Attesting (last 1h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Genuine missed attestations in the LAST 24 HOURS (rolling window): committee slots that failed for a node-side reason, excluding benign races and correct rejections of invalid proposals. This can read 0 while the lifetime totals in the Duties row are non-zero — that means past failures, none recent. 0 is healthy.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "yellow",
                "value": 1
              },
              {
                "color": "red",
                "value": 5
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 8,
        "y": 1
      },
      "id": 3,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"}[24h] offset 24h)))) or vector(0)))",
          "refId": "A"
        }
      ],
      "title": "Failed attestations (24h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Genuine proposal faults in the LAST 24 HOURS (rolling window): checkpoint proposal failures plus block build failures, excluding slots skipped for too few valid transactions. This can read 0 while the lifetime totals in the Duties row are non-zero — that means past failures, none recent. 0 is healthy.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "yellow",
                "value": 1
              },
              {
                "color": "red",
                "value": 3
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 12,
        "y": 1
      },
      "id": 4,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)) + (sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{instance=~\"$instance\", aztec_error_type!~\"insufficient_txs|insufficient_valid_txs\"}[24h] offset 24h)))) or vector(0)))",
          "refId": "A"
        }
      ],
      "title": "Failed proposals (24h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Failed block re-executions in the last 24 hours. Every node re-executes blocks; 0 is healthy.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "red",
                "value": 1
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 16,
        "y": 1
      },
      "id": 5,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)))",
          "refId": "A"
        }
      ],
      "title": "Failed re-executions (24h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Gap between the node's chain tip and the proven tip. Near 0 means synced.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "yellow",
                "value": 5
              },
              {
                "color": "red",
                "value": 20
              }
            ]
          },
          "unit": "none"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 4,
        "x": 20,
        "y": 1
      },
      "id": 6,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max(aztec_archiver_block_height{instance=~\"$instance\", aztec_status=\"proposed\"}) - max(aztec_archiver_block_height{instance=~\"$instance\", aztec_status=\"checkpointed\"})",
          "refId": "A"
        }
      ],
      "title": "Sync gap (blocks)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 107,
      "type": "stat",
      "title": "Current epoch",
      "description": "The current epoch number (informational).",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "text",
                "value": null
              }
            ]
          },
          "unit": "none",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 6,
        "x": 0,
        "y": 5
      },
      "options": {
        "colorMode": "none",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max(aztec_validator_current_epoch{instance=~\"$instance\"})",
          "refId": "A"
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 112,
      "type": "table",
      "title": "Node info",
      "description": "Node identity and version reported by the node (from target_info).",
      "fieldConfig": {
        "defaults": {
          "custom": {
            "align": "auto",
            "filterable": false
          },
          "mappings": [],
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              }
            ]
          }
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 12,
        "x": 6,
        "y": 5
      },
      "options": {
        "showHeader": true,
        "cellHeight": "sm",
        "footer": {
          "show": false
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "target_info{instance=~\"$instance\"}",
          "format": "table",
          "instant": true,
          "refId": "A"
        }
      ],
      "transformations": [
        {
          "id": "organize",
          "options": {
            "excludeByName": {
              "Time": true,
              "Value": true,
              "__name__": true,
              "job": true,
              "instance": true,
              "aztec_registry_address": true,
              "aztec_rollup_address": true,
              "aztec_rollup_version": true,
              "os_type": true,
              "telemetry_sdk_language": true,
              "telemetry_sdk_name": true,
              "telemetry_sdk_version": true,
              "otel_scope_name": true,
              "otel_scope_version": true,
              "otel_scope_schema_url": true,
              "exported_instance": true,
              "exported_job": true,
              "network": true,
              "node_role": true
            },
            "renameByName": {
              "service_version": "Version",
              "aztec_node_role": "Role",
              "os_version": "OS"
            },
            "indexByName": {
              "service_version": 0,
              "aztec_node_role": 1,
              "os_version": 2
            }
          }
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Proposal slots the node skipped in the last 24 hours before building, because no publisher could afford the proposal or because it had too few peers. Each one is a lost proposal. 0 is healthy. Needs node v6.0.0 or later.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "red",
                "value": 1
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "x": 18,
        "y": 5,
        "w": 6,
        "h": 4
      },
      "id": 116,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"}[24h] offset 24h)))) or vector(0)))",
          "refId": "A"
        }
      ],
      "title": "Skipped proposals (24h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Votes cast against a committee position held by one of your validators in the current slashing round, next to the number of votes that executes the slash. Any vote needs attention. The count resets every round, but a slash that reached the quorum still executes later (about 3 days on mainnet). Votes cast while the node is offline are not counted.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "red",
                "value": 1
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": [
          {
            "matcher": {
              "id": "byName",
              "options": "Quorum"
            },
            "properties": [
              {
                "id": "color",
                "value": {
                  "mode": "fixed",
                  "fixedColor": "text"
                }
              }
            ]
          }
        ]
      },
      "gridPos": {
        "x": 0,
        "y": 9,
        "w": 6,
        "h": 4
      },
      "id": 117,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value_and_name"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max(aztec_slasher_own_validator_current_round_votes_max{instance=~\"$instance\"})",
          "refId": "A",
          "legendFormat": "Votes"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max(aztec_slasher_quorum_size{instance=~\"$instance\"})",
          "refId": "B",
          "legendFormat": "Quorum"
        }
      ],
      "title": "Slash votes (current round)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Executed slashes against your validators in the last 7 days. 0 is healthy. A slashed validator whose stake falls below the ejection threshold leaves the validator set.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              },
              {
                "color": "red",
                "value": 1
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "x": 6,
        "y": 9,
        "w": 6,
        "h": 4
      },
      "id": 118,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d] offset 7d))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d] offset 7d))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d] offset 7d)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d] offset 7d)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_slasher_own_validator_slashed_count{instance=~\"$instance\"}[7d] offset 7d)))) or vector(0)))",
          "refId": "A"
        }
      ],
      "title": "Validators slashed (7d)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "How many more proposals the lowest-funded publisher pays for at current L1 fees. Below 20 a top-up is due. The node skips a proposal slot when none of the publishers of that validator can pay, even if another publisher of the node has ETH. An L1 gas spike lowers this number. Needs node v6.0.0 or later.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "red",
                "value": null
              },
              {
                "color": "yellow",
                "value": 1
              },
              {
                "color": "green",
                "value": 20
              }
            ]
          },
          "unit": "none",
          "decimals": 0,
          "noValue": "not reported"
        },
        "overrides": []
      },
      "gridPos": {
        "x": 12,
        "y": 9,
        "w": 6,
        "h": 4
      },
      "id": 119,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "min(aztec_l1_publisher_sends_affordable{instance=~\"$instance\", aztec_l1_tx_scope=\"sequencer\"})",
          "refId": "A"
        }
      ],
      "title": "Proposals affordable",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Attester keys and publisher accounts the node loaded from its keystore. 0 attesters means the node performs no validator duties.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "red",
                "value": null
              },
              {
                "color": "green",
                "value": 1
              }
            ]
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "x": 18,
        "y": 9,
        "w": 6,
        "h": 4
      },
      "id": 120,
      "options": {
        "colorMode": "background",
        "graphMode": "none",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        },
        "textMode": "value_and_name"
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_validator_loaded_attesters_count{instance=~\"$instance\"})",
          "refId": "A",
          "legendFormat": "Attesters"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_l1_publisher_loaded_count{instance=~\"$instance\"})",
          "refId": "B",
          "legendFormat": "Publishers"
        }
      ],
      "title": "Keys loaded",
      "type": "stat"
    },
    {
      "collapsed": false,
      "gridPos": {
        "h": 1,
        "w": 24,
        "x": 0,
        "y": 13
      },
      "id": 101,
      "title": "Duties",
      "type": "row",
      "panels": []
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Running totals of successful vs failed attestations, cumulative since node start (not a 24-hour window). Both lines should climb; the failed line should stay flat.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 5
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 0,
        "y": 14
      },
      "id": 7,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_validator_attestation_success_count{instance=~\"$instance\"})",
          "legendFormat": "successful (total)",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"block_number_already_exists\"})",
          "legendFormat": "failed (total)",
          "refId": "B"
        }
      ],
      "title": "Attestations: successful vs failed",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Cumulative count of failed attestations by reason (committee slots), since node start (not a 24-hour window). block_number_already_exists is a benign internal race and is not counted as a missed attestation in the headline stat. A non-zero total can be historical; check the 24-hour 'Failed attestations' headline stat for recent failures.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 5
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 12,
        "y": 14
      },
      "id": 8,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_error_type) (aztec_validator_attestation_failed_node_issue_count{instance=~\"$instance\", aztec_is_committee_member=\"true\", aztec_error_type!=\"\", aztec_error_type!=\"block_number_already_exists\"})",
          "legendFormat": "{{aztec_error_type}}",
          "refId": "A"
        }
      ],
      "title": "Failed attestations by reason",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Blocks this node built, by status, as cumulative totals since node start (not a 24-hour window). The node builds blocks, then packs them into a checkpoint that is proposed to L1.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 5
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 0,
        "y": 22
      },
      "id": 9,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_status) (aztec_sequencer_block_count{instance=~\"$instance\"})",
          "legendFormat": "{{aztec_status}}",
          "refId": "A"
        }
      ],
      "title": "Blocks built (total)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Cumulative totals since the node started (not a 24-hour window). Proposed = checkpoints this node broadcast. Failed = proposal attempts that failed (see the by-reason panel). Not landed = broadcast, but not published on L1: too few attestations, an L1 transaction failure, or a problem with the previous checkpoint. One lost proposal can be in both of the last two.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 5
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 12,
        "y": 22
      },
      "id": 10,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_sequencer_checkpoint_proposal_success_count{instance=~\"$instance\"})",
          "legendFormat": "proposed (success)",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\"})",
          "legendFormat": "failed",
          "refId": "B"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(aztec_sequencer_pipeline_discards_count{instance=~\"$instance\"})",
          "legendFormat": "not landed on L1",
          "refId": "C"
        }
      ],
      "title": "Checkpoint proposals (total)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 115,
      "type": "timeseries",
      "title": "Checkpoint proposal failures by reason",
      "description": "Cumulative count since node start, by reason. Proposal failures (for example header_validation_failed) are real faults. Lines that start with 'skipped:' are proposal slots the node gave up before building: no affordable publisher, or too few peers. A non-zero total can be historical: check the 24-hour 'Failed proposals' and 'Skipped proposals' tiles to see whether the problem is recent.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 24,
        "x": 0,
        "y": 30
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_error_type) (aztec_sequencer_checkpoint_proposal_failed_count{instance=~\"$instance\", aztec_error_type!=\"\"})",
          "legendFormat": "{{aztec_error_type}}",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_error_type) (aztec_sequencer_checkpoint_precheck_failed_count{instance=~\"$instance\", aztec_error_type=~\"insufficient_publisher_balance|no_peers\"})",
          "refId": "B",
          "legendFormat": "skipped: {{aztec_error_type}}"
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 113,
      "type": "timeseries",
      "title": "Attested epochs per attester",
      "description": "Attested epochs for each attester key on this node. Each key is a separate line; a flat or declining line means that key is missing its duties even if the others are fine. On a single-attester node this shows one line.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 0,
        "y": 38
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_attester_address) (aztec_validator_attested_epoch_count{instance=~\"$instance\", aztec_attester_address=~\"$attester\"})",
          "legendFormat": "{{aztec_attester_address}}",
          "refId": "A"
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 114,
      "type": "timeseries",
      "title": "Attester participation rate",
      "description": "Each attester's attested-epoch count relative to the current epoch, as a percentage. A key trending below the others is under-participating. On a single-attester node this shows one line.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "percent",
          "decimals": 1,
          "max": 100,
          "min": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 12,
        "y": 38
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_attester_address) (aztec_validator_attested_epoch_count{instance=~\"$instance\", aztec_attester_address=~\"$attester\"}) / on() group_left() max(aztec_validator_current_epoch{instance=~\"$instance\"}) * 100",
          "legendFormat": "{{aztec_attester_address}}",
          "refId": "A"
        }
      ]
    },
    {
      "collapsed": false,
      "gridPos": {
        "h": 1,
        "w": 24,
        "x": 0,
        "y": 46
      },
      "id": 102,
      "title": "L1 Costs",
      "type": "row",
      "panels": []
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Measured total L1 transaction fees paid by this node over the last 24 hours. The node reports fees only when it lands a propose transaction, so this stays empty until the first successful block publish since the node's last restart.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "thresholds"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "green",
                "value": null
              }
            ]
          },
          "unit": "none",
          "decimals": 6,
          "noValue": "no publishes yet"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 6,
        "x": 0,
        "y": 47
      },
      "id": 11,
      "options": {
        "colorMode": "value",
        "graphMode": "area",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(increase(aztec_l1_publisher_tx_total_fee_eth_sum{instance=~\"$instance\"}[24h]))",
          "legendFormat": "ETH spent (24h)",
          "refId": "A"
        }
      ],
      "title": "ETH spent on L1 (24h)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Publisher account balance in ETH, read every minute. Whether this is enough depends on current L1 fees: see the 'Proposals affordable' tile.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "fixed",
            "fixedColor": "blue"
          },
          "thresholds": {
            "mode": "absolute",
            "steps": [
              {
                "color": "blue",
                "value": null
              }
            ]
          },
          "unit": "none",
          "decimals": 4
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 6,
        "x": 6,
        "y": 47
      },
      "id": 12,
      "options": {
        "colorMode": "background",
        "graphMode": "area",
        "reduceOptions": {
          "calcs": [
            "lastNotNull"
          ],
          "fields": "",
          "values": false
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (aztec_address_sender) (aztec_l1_publisher_balance_eth{instance=~\"$instance\"})",
          "legendFormat": "{{aztec_address_sender}}",
          "refId": "A"
        }
      ],
      "title": "Publisher balance (ETH)",
      "type": "stat"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "L1 transactions sent in the last 24h, by outcome.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "bars",
            "fillOpacity": 60
          },
          "unit": "short",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 4,
        "w": 12,
        "x": 12,
        "y": 47
      },
      "id": 13,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "right",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)))",
          "legendFormat": "mined",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_reverted_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)))",
          "legendFormat": "reverted",
          "refId": "B"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_cancelled_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)))",
          "legendFormat": "cancelled",
          "refId": "C"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "round((sum((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h] offset 24h))) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) > 0)) or ((((max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) - max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h] offset 24h))) > sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h]))) or (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (increase(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (sum by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (resets(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) > 0))) > 0 or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) or (max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h])) unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_l1_tx_not_mined_count{instance=~\"$instance\"}[24h] offset 24h)))) or vector(0)))",
          "legendFormat": "not mined",
          "refId": "D"
        }
      ],
      "title": "L1 transaction outcomes (24h)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Publisher account balance over time, read every minute. A steady downward slope is your L1 spend rate.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 10
          },
          "unit": "none",
          "decimals": 4
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 0,
        "y": 51
      },
      "id": 14,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (aztec_address_sender) (aztec_l1_publisher_balance_eth{instance=~\"$instance\"})",
          "legendFormat": "{{aztec_address_sender}}",
          "refId": "A"
        }
      ],
      "title": "Publisher balance trend",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "L1 gas price this node is paying (p50/p90). Higher gas means higher spend per proposal. No data until this node proposes.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "showPoints": "always",
            "pointSize": 6,
            "spanNulls": true
          },
          "unit": "none"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 12,
        "y": 51
      },
      "id": 15,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "histogram_quantile(0.5, sum by (instance, le) (rate(aztec_l1_publisher_gas_price_gwei_bucket{instance=~\"$instance\"}[$__rate_interval])))",
          "legendFormat": "p50",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "histogram_quantile(0.9, sum by (instance, le) (rate(aztec_l1_publisher_gas_price_gwei_bucket{instance=~\"$instance\"}[$__rate_interval])))",
          "legendFormat": "p90",
          "refId": "B"
        }
      ],
      "title": "L1 gas price (gwei)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 106,
      "type": "timeseries",
      "title": "L1 gas used per tx: calldata vs blob",
      "description": "Average L1 gas per transaction over the last 24 hours, split into calldata gas and blob gas. For a rollup, blob gas is usually the larger share. No data until this node proposes (fee metrics start at the first successful publish after a restart).",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 10
          },
          "unit": "suffix:gas",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 12,
        "x": 0,
        "y": 60
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(increase(aztec_l1_publisher_tx_calldata_gas_sum{instance=~\"$instance\"}[24h])) / clamp_min(sum(increase(aztec_l1_publisher_tx_calldata_gas_count{instance=~\"$instance\"}[24h])), 1)",
          "legendFormat": "calldata gas (avg/tx, 24h)",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(increase(aztec_l1_publisher_tx_blobdata_gas_used_sum{instance=~\"$instance\"}[24h])) / clamp_min(sum(increase(aztec_l1_publisher_tx_blobdata_gas_used_count{instance=~\"$instance\"}[24h])), 1)",
          "legendFormat": "blob gas (avg/tx, 24h)",
          "refId": "B"
        }
      ]
    },
    {
      "collapsed": false,
      "gridPos": {
        "h": 1,
        "w": 24,
        "x": 0,
        "y": 68
      },
      "id": 104,
      "title": "Server health",
      "type": "row",
      "panels": []
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "CPU usage as a share of all cores (1.0 = fully busy). Load scales with the number of nodes you run, not the number of attesters per node.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 10
          },
          "unit": "percentunit",
          "max": 1,
          "min": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 0,
        "y": 69
      },
      "id": 17,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (instance) (process_cpu_utilization{instance=~\"$instance\", process_cpu_state=\"user\"})",
          "legendFormat": "user",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum by (instance) (process_cpu_utilization{instance=~\"$instance\", process_cpu_state=\"system\"})",
          "legendFormat": "system",
          "refId": "B"
        }
      ],
      "title": "CPU",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Memory used by the node process.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 10
          },
          "unit": "bytes"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 8,
        "y": 69
      },
      "id": 18,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (instance) (process_memory_usage{instance=~\"$instance\"})",
          "legendFormat": "{{instance}}",
          "refId": "A"
        }
      ],
      "title": "Memory",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Disk used by the node's databases.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "bytes"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 16,
        "y": 69
      },
      "id": 19,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (instance, aztec_db_type) (aztec_db_used_size_bytes{instance=~\"$instance\"})",
          "legendFormat": "{{aztec_db_type}}",
          "refId": "A"
        }
      ],
      "title": "Disk used (databases)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "Connected peers and healthy peers. Too few healthy peers slows attestation and block propagation.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "none"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 0,
        "y": 77
      },
      "id": 20,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (instance) (aztec_peer_manager_peer_count_peers{instance=~\"$instance\"})",
          "legendFormat": "connected",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (instance) (aztec_peer_manager_healthy_peer_count_peers{instance=~\"$instance\"})",
          "legendFormat": "healthy",
          "refId": "B"
        }
      ],
      "title": "Peers connected",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "The L2 block height this node has synced to. Should be a steadily rising line. (L1 height is shown separately in the L1 connection panel.)",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "none"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 8,
        "y": 77
      },
      "id": 21,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max by (instance) (aztec_archiver_block_height{instance=~\"$instance\", aztec_status=\"proposed\"})",
          "legendFormat": "L2 block height",
          "refId": "A"
        }
      ],
      "title": "L2 blocks synced",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "description": "How far behind real time the node's processing loop is (p90). High values mean the node is overloaded.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "ms"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 16,
        "y": 77
      },
      "id": 22,
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "avg by (instance) (nodejs_eventloop_delay_p90_nanoseconds{instance=~\"$instance\"}) / 1e6",
          "legendFormat": "event-loop p90",
          "refId": "A"
        }
      ],
      "title": "Processing lag (event-loop p90)",
      "type": "timeseries"
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 111,
      "type": "timeseries",
      "title": "L1 connection (L1 block height)",
      "description": "The L1 block height the node's publisher is tracking. This line should keep climbing (L1 produces a block roughly every 12 seconds). A flat line means the L1 RPC endpoint is unreachable or stuck.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "none",
          "decimals": 0
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 0,
        "y": 85
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "max by (instance)(aztec_l1_block_height{instance=~\"$instance\"})",
          "legendFormat": "L1 block height",
          "refId": "A"
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 108,
      "type": "timeseries",
      "title": "Network errors & dropped packets",
      "description": "Host network interface errors and dropped packets (per second). Non-zero values indicate NIC or driver problems on the host.",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2
          },
          "unit": "none",
          "decimals": 2
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 8,
        "y": 85
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(rate(system_network_errors_total{instance=~\"$instance\"}[$__rate_interval]))",
          "legendFormat": "errors/s",
          "refId": "A"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(rate(system_network_dropped_total{instance=~\"$instance\"}[$__rate_interval]))",
          "legendFormat": "dropped/s",
          "refId": "B"
        }
      ]
    },
    {
      "datasource": {
        "type": "prometheus",
        "uid": "${DS_PROMETHEUS}"
      },
      "id": 109,
      "type": "timeseries",
      "title": "Network I/O",
      "description": "Host network throughput (bytes per second, transmit + receive).",
      "fieldConfig": {
        "defaults": {
          "color": {
            "mode": "palette-classic"
          },
          "custom": {
            "drawStyle": "line",
            "lineWidth": 2,
            "fillOpacity": 10
          },
          "unit": "Bps"
        },
        "overrides": []
      },
      "gridPos": {
        "h": 8,
        "w": 8,
        "x": 16,
        "y": 85
      },
      "options": {
        "legend": {
          "displayMode": "list",
          "placement": "bottom",
          "showLegend": true
        },
        "tooltip": {
          "mode": "multi"
        }
      },
      "targets": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "expr": "sum(rate(system_network_io_total{instance=~\"$instance\"}[$__rate_interval]))",
          "legendFormat": "throughput",
          "refId": "A"
        }
      ]
    },
    {
      "collapsed": true,
      "gridPos": {
        "h": 1,
        "w": 24,
        "x": 0,
        "y": 93
      },
      "id": 105,
      "title": "HA signing & node internals",
      "type": "row",
      "panels": [
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "description": "Latest checkpoint height seen by the archiver. The node groups block production into checkpoints.",
          "fieldConfig": {
            "defaults": {
              "color": {
                "mode": "palette-classic"
              },
              "custom": {
                "drawStyle": "line",
                "lineWidth": 2
              },
              "unit": "none"
            },
            "overrides": []
          },
          "gridPos": {
            "h": 8,
            "w": 12,
            "x": 0,
            "y": 94
          },
          "id": 23,
          "options": {
            "legend": {
              "displayMode": "list",
              "placement": "bottom",
              "showLegend": true
            },
            "tooltip": {
              "mode": "multi"
            }
          },
          "targets": [
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "avg by (instance) (aztec_archiver_checkpoint_height{instance=~\"$instance\"})",
              "legendFormat": "checkpoint height",
              "refId": "A"
            }
          ],
          "title": "Checkpoint height",
          "type": "timeseries"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "description": "High-availability signer outcomes per minute. Slashing-protection counts signatures that the signer refused because the same duty was already signed with different data. In a high-availability pair this is normal for proposals and slashing votes.",
          "fieldConfig": {
            "defaults": {
              "color": {
                "mode": "palette-classic"
              },
              "custom": {
                "drawStyle": "line",
                "lineWidth": 2
              },
              "unit": "none"
            },
            "overrides": []
          },
          "gridPos": {
            "h": 8,
            "w": 12,
            "x": 12,
            "y": 94
          },
          "id": 25,
          "options": {
            "legend": {
              "displayMode": "list",
              "placement": "bottom",
              "showLegend": true
            },
            "tooltip": {
              "mode": "multi"
            }
          },
          "targets": [
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (instance) (rate(aztec_ha_signer_signing_success_count{instance=~\"$instance\"}[$__rate_interval])) * 60",
              "legendFormat": "success/min",
              "refId": "A"
            },
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (instance) (rate(aztec_ha_signer_signing_error_count{instance=~\"$instance\"}[$__rate_interval])) * 60",
              "legendFormat": "error/min",
              "refId": "B"
            },
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (instance) (rate(aztec_ha_signer_slashing_protection_count{instance=~\"$instance\"}[$__rate_interval])) * 60",
              "legendFormat": "slashing-protection/min",
              "refId": "C"
            }
          ],
          "title": "HA signer outcomes",
          "type": "timeseries"
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "id": 110,
          "type": "timeseries",
          "title": "HA signing latency",
          "description": "Average end-to-end HA signing time by duty type (lock + sign + record). Only meaningful for multi-node high-availability setups; rising latency suggests the lock coordination is degrading and risks missed duties. Single-node operators can ignore this.",
          "fieldConfig": {
            "defaults": {
              "color": {
                "mode": "palette-classic"
              },
              "custom": {
                "drawStyle": "line",
                "lineWidth": 2
              },
              "unit": "ms",
              "decimals": 1
            },
            "overrides": []
          },
          "gridPos": {
            "h": 8,
            "w": 12,
            "x": 0,
            "y": 102
          },
          "options": {
            "legend": {
              "displayMode": "list",
              "placement": "bottom",
              "showLegend": true
            },
            "tooltip": {
              "mode": "multi"
            }
          },
          "targets": [
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (aztec_ha_signer_duty_type)(aztec_ha_signer_signing_duration_milliseconds_sum{instance=~\"$instance\"}) / sum by (aztec_ha_signer_duty_type)(aztec_ha_signer_signing_duration_milliseconds_count{instance=~\"$instance\"})",
              "legendFormat": "{{aztec_ha_signer_duty_type}}",
              "refId": "A"
            }
          ]
        },
        {
          "datasource": {
            "type": "prometheus",
            "uid": "${DS_PROMETHEUS}"
          },
          "description": "World-state critical errors and silently-skipped public processing.",
          "fieldConfig": {
            "defaults": {
              "color": {
                "mode": "palette-classic"
              },
              "custom": {
                "drawStyle": "line",
                "lineWidth": 2
              },
              "unit": "none"
            },
            "overrides": []
          },
          "gridPos": {
            "h": 8,
            "w": 12,
            "x": 12,
            "y": 102
          },
          "id": 26,
          "options": {
            "legend": {
              "displayMode": "list",
              "placement": "bottom",
              "showLegend": true
            },
            "tooltip": {
              "mode": "multi"
            }
          },
          "targets": [
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (instance) (increase(aztec_world_state_critical_error_count{instance=~\"$instance\"}[$__rate_interval]))",
              "legendFormat": "world-state critical errors",
              "refId": "A"
            },
            {
              "datasource": {
                "type": "prometheus",
                "uid": "${DS_PROMETHEUS}"
              },
              "expr": "sum by (instance) (increase(aztec_public_processor_silently_skipped_count{instance=~\"$instance\"}[$__rate_interval]))",
              "legendFormat": "silently skipped",
              "refId": "B"
            }
          ],
          "title": "Internal errors",
          "type": "timeseries"
        }
      ]
    }
  ]
}
DASHBOARD_EOF
}
write_alerts_yaml() { cat > "$1" <<'ALERTS_EOF'
# Recommended Prometheus alert rules for a self-hosted Aztec sequencer/validator node.
#
# This is a portable starting point you run inside your OWN Prometheus. It has no
# dependency on any external service. Tune thresholds and `for:` durations to your
# setup before relying on them in production.
#
# Target version: v6.0.0 or later. Metric names verified against a live v6.2.0 node and
# the node's metric definitions from v6.0.0 to v6.2.0.
# See https://docs.aztec.network/operate/operators/concepts/monitoring
#
# The rules are grouped to match the dashboard: "Am I OK?" health, duties, costs,
# server health, and a few internal-correctness checks.
#
# Label note: these rules group by `instance` (the Prometheus scrape target). If you
# scrape multiple nodes in one Prometheus, each fires per node. If you run several node
# processes, give each one its own collector and scrape target with its own `instance`
# label. The node replaces a pinned service.instance.id with a new random id at each start.
#
# Grafana-managed alerting is an alternative: recreate these as Grafana alert rules
# pointing at the same Prometheus datasource. The PromQL below transfers directly.

groups:
  - name: aztec-health
    rules:
      - alert: AztecNodeDown
        # The scrape target itself is unreachable.
        expr: up{job="aztec-node"} == 0
        for: 2m
        labels:
          severity: critical
        annotations:
          summary: "Node is down ({{ $labels.instance }})"
          description: "Prometheus cannot scrape the node's metrics endpoint. The node process may be down, or the metrics port is unreachable. Check the process and the metrics endpoint."

      - alert: AztecNodeMetricsMissing
        # Prometheus scrapes the OpenTelemetry collector, not the node. If the node stops while
        # the collector runs, `up` stays 1. The collector drops the node's series 5 minutes
        # after the last export, so this alert fires about 8 minutes after the node stops.
        # The event-loop metric exists during the initial sync too, but not while the node waits
        # in standby for a compatible rollup. The archiver metric is a fallback in case a later
        # release renames it. Only a node that reported in the last 7 days can fire; a node that
        # never reported is AztecNodeNeverReported.
        expr: |
          up{job="aztec-node"} == 1
          unless on (instance) (nodejs_eventloop_delay_p90_nanoseconds or aztec_archiver_block_height)
          and on (instance) (last_over_time(nodejs_eventloop_delay_p90_nanoseconds[7d]) or last_over_time(aztec_archiver_block_height[7d]))
        for: 3m
        labels:
          severity: critical
        annotations:
          summary: "Node stopped reporting metrics ({{ $labels.instance }})"
          description: "The metrics collector answers, but the node has sent it no metrics for several minutes. The node process has probably stopped, or it cannot reach the collector. Check the node process and its logs, then OTEL_EXPORTER_OTLP_METRICS_ENDPOINT. A node that waits in standby for a compatible rollup (the log says 'Entering standby mode') also sends no metrics."

      - alert: AztecNodeNeverReported
        # A new target whose node is not started, waits in standby before a rollup upgrade, or
        # sends its metrics elsewhere. Expected for a prepared standby node, so a warning.
        expr: |
          up{job="aztec-node"} == 1
          unless on (instance) (last_over_time(nodejs_eventloop_delay_p90_nanoseconds[7d]) or last_over_time(aztec_archiver_block_height[7d]))
        for: 20m
        labels:
          severity: warning
        annotations:
          summary: "No metrics from the node yet ({{ $labels.instance }})"
          description: "The metrics collector answers, but it has received no metrics from the node in the last 7 days. The node is not started, waits in standby for a compatible rollup (the log says 'Entering standby mode'), or does not send metrics to this collector. Check the node log, then OTEL_EXPORTER_OTLP_METRICS_ENDPOINT."

      - alert: AztecNoNewBlocks
        # No new proposed block height in 10 minutes = the node is not following the chain.
        expr: max by (instance) (increase(aztec_archiver_block_height{aztec_status="proposed"}[10m])) == 0
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "No new blocks for 10 minutes ({{ $labels.instance }})"
          description: "The node has not seen a new block in the last 10 minutes. It may be disconnected from peers or its L1 RPC. Check peers, L1 RPC reachability, and logs."

      - alert: AztecNotSynced
        # Synced L1 height not advancing for 5 minutes = the L1 RPC is stale or unreachable.
        # The second term ignores the flat last value of a process that has already stopped: after
        # a restart the node reports under a new exported_instance.
        expr: increase(aztec_archiver_l1_block_height[5m]) == 0 and aztec_archiver_l1_block_height
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "Node not keeping up with L1 ({{ $labels.instance }})"
          description: "The node's synced L1 block height has not moved in 5 minutes. The L1 execution/beacon RPC may be down, lagging, or misconfigured. Verify the L1 endpoints."

      - alert: AztecL1RpcStuck
        # The publisher's view of the L1 height stops advancing = the L1 RPC is stuck.
        # L1 produces a block roughly every 12s, so zero growth over 10m means the RPC
        # endpoint is unreachable or stalled.
        # The second term ignores a stopped process, as in AztecNotSynced.
        expr: increase(aztec_l1_block_height[10m]) == 0 and aztec_l1_block_height
        for: 3m
        labels:
          severity: critical
        annotations:
          summary: "L1 RPC appears stuck ({{ $labels.instance }})"
          description: "The L1 block height the node is tracking has not advanced in 10 minutes. The node's L1 RPC endpoint is likely unreachable or stalled. Check the L1 execution RPC and beacon endpoint configuration and connectivity."

  - name: aztec-duties
    rules:
      - alert: AztecFailedAttestations
        # A genuine missed attestation = the node was on the committee, was due to attest,
        # and failed for a node-side reason. We therefore:
        #  - filter aztec_is_committee_member="true" (the metric is also split on the
        #    "false" series, so summing both double-counts a single event), and
        #  - exclude aztec_error_type="block_number_already_exists" (a benign internal race
        #    of attesting to an already-known block, not a missed duty), mirroring the
        #    insufficient_txs benign-filter precedent.
        # bad_proposal failures are excluded entirely: those are the validator correctly
        # refusing to attest to an invalid block, which is correct behavior, not a fault.
        # Restart-safe check for new failures in the last hour. The node exports these counters
        # as gauges that reset to 0 on a restart, and a restart also gives every series a new
        # exported_instance (the node ignores a pinned service.instance.id). Each counter is
        # first grouped by the node's own labels and exported_instance, so a label that the
        # collector or Prometheus adds or changes does not split a counter. Per group, with
        # L = latest value in the last hour, O = latest value in the day before that hour,
        # M = lowest value in the last hour:
        #  1. L - O > 0: new failures in the same process (also across a scrape gap or an
        #     export pause).
        #  2. M < O: the count went down, which is a restart that kept the labels (a future
        #     node that honours a pinned instance id).
        #  3. A group with no value in the day before counts: a new label value,
        #     or a new exported_instance after a restart. This counts only if the node sent
        #     this metric in that day (a running node has a zero series of it once its
        #     initial archiver sync ends), so a fresh Prometheus does not count old values
        #     as new.
        # Accepted gaps: a restart that keeps the labels and comes back with exactly the old
        # count is missed. In the first hour of a fresh Prometheus or after an instance
        # rename, a first failure on a new group is missed (later ones are counted). After
        # more than a day without this metric, a failure in the first minutes after it
        # returns can be missed (AztecNodeDown covers the outage itself).
        expr: |
          sum by (instance) (
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1h]))
              - on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1d] offset 1h))
            ) > 0
            or
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1h]))
              and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              (
                min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1h]))
                < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1d] offset 1h))
              )
            )
            or
            (
              (
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1h]))
                unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1d] offset 1h))
              )
              and on (instance) count by (instance) (last_over_time(aztec_validator_attestation_failed_node_issue_count{aztec_is_committee_member="true", aztec_error_type!="block_number_already_exists"}[1d] offset 1h))
            )
          ) > 0
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "Failed attestations ({{ $labels.instance }})"
          description: "The node missed one or more attestations it was due to make in the last hour. Sustained failures precede an inactivity penalty. Check resources, peers, and logs; see the 'Failed attestations by reason' panel."

      - alert: AztecFailedProposals
        # Genuine proposal failures = checkpoint-proposal faults (all real) plus block-build
        # faults, excluding the benign tx-shortage error types.
        # Restart-safe check for new failures in the last hour. The node exports these counters
        # as gauges that reset to 0 on a restart, and a restart also gives every series a new
        # exported_instance (the node ignores a pinned service.instance.id). Each counter is
        # first grouped by the node's own labels and exported_instance, so a label that the
        # collector or Prometheus adds or changes does not split a counter. Per group, with
        # L = latest value in the last hour, O = latest value in the day before that hour,
        # M = lowest value in the last hour:
        #  1. L - O > 0: new failures in the same process (also across a scrape gap or an
        #     export pause).
        #  2. M < O: the count went down, which is a restart that kept the labels (a future
        #     node that honours a pinned instance id).
        #  3. A group with no value in the day before counts: a new label value (a failure reason without a zero series),
        #     or a new exported_instance after a restart. This counts only if the node sent
        #     this metric in that day (a running node has a zero series of it once its
        #     initial archiver sync ends), so a fresh Prometheus does not count old values
        #     as new.
        # Accepted gaps: a restart that keeps the labels and comes back with exactly the old
        # count is missed. In the first hour of a fresh Prometheus or after an instance
        # rename, a first failure on a new group is missed (later ones are counted). After
        # more than a day without this metric, a failure in the first minutes after it
        # returns can be missed (AztecNodeDown covers the outage itself).
        # Each counter is summed on its own and the two are joined with `or`, so a node that
        # reports only one of them is still covered.
        # Exclude aztec_error_type insufficient_txs AND insufficient_valid_txs on the
        # block-proposal term: both mark a slot skipped for having too few (valid)
        # transactions to build a block (benign on a quiet network), not a real fault.
        # checkpoint_proposal_failed error types (header_validation_failed, block_build_failed)
        # are all genuine faults and are kept.
        expr: |
          sum by (instance) (
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1h]))
              - on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1d] offset 1h))
            ) > 0
            or
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1h]))
              and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              (
                min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1h]))
                < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1d] offset 1h))
              )
            )
            or
            (
              (
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1h]))
                unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1d] offset 1h))
              )
              and on (instance) count by (instance) (last_over_time(aztec_sequencer_block_proposal_failed_count{aztec_error_type!~"insufficient_txs|insufficient_valid_txs"}[1d] offset 1h))
            )
          ) > 0
          or
          sum by (instance) (
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1h]))
              - on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1d] offset 1h))
            ) > 0
            or
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1h]))
              and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              (
                min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1h]))
                < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1d] offset 1h))
              )
            )
            or
            (
              (
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1h]))
                unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1d] offset 1h))
              )
              and on (instance) count by (instance) (last_over_time(aztec_sequencer_checkpoint_proposal_failed_count[1d] offset 1h))
            )
          ) > 0
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "Failed proposals ({{ $labels.instance }})"
          description: "The node had one or more genuine block or checkpoint proposal failures in the last hour (benign too-few-transaction skips are excluded). Review L1 connectivity, publisher balance, and logs; see the 'Checkpoint proposal failures by reason' panel."

      - alert: AztecProposalSkipped
        # The node skips its proposal slot before building when no publisher can afford the
        # proposal or when it has too few peers. These skips are recorded only on the precheck
        # counter, so AztecFailedProposals does not see them.
        # The fee-cap reason is excluded: the node checks the fees again at the next L1 slot, so
        # one count is not yet a missed proposal. The check is on by default from v6.2.0
        # (SEQ_SKIP_BUILDING_ABOVE_L1_FEE_CAPS). If fees stay high, the slot is missed.
        # Its name is l1_fee_above_cap on the v6 line and l1_gas_price_above_cap on the node's
        # main branch. Also not alerted: rollup_contract_check_failed, slot_mismatch and
        # block_number_mismatch.
        # Restart-safe check for new failures in the last hour. The node exports these counters
        # as gauges that reset to 0 on a restart, and a restart also gives every series a new
        # exported_instance (the node ignores a pinned service.instance.id). Each counter is
        # first grouped by the node's own labels and exported_instance, so a label that the
        # collector or Prometheus adds or changes does not split a counter. Per group, with
        # L = latest value in the last hour, O = latest value in the day before that hour,
        # M = lowest value in the last hour:
        #  1. L - O > 0: new failures in the same process (also across a scrape gap or an
        #     export pause).
        #  2. M < O: the count went down, which is a restart that kept the labels (a future
        #     node that honours a pinned instance id).
        #  3. A group with no value in the day before counts: a new label value (no_peers has no zero series),
        #     or a new exported_instance after a restart. This counts only if the node sent
        #     this metric in that day (a running node has a zero series of it once its
        #     initial archiver sync ends), so a fresh Prometheus does not count old values
        #     as new.
        # Accepted gaps: a restart that keeps the labels and comes back with exactly the old
        # count is missed. In the first hour of a fresh Prometheus or after an instance
        # rename, a first failure on a new group is missed (later ones are counted). After
        # more than a day without this metric, a failure in the first minutes after it
        # returns can be missed (AztecNodeDown covers the outage itself).
        # for: 5m lets AztecPublisherCannotAffordProposal (for: 5m) fire first, so the
        # Alertmanager inhibit rule can hold back the balance-caused skip alert.
        expr: |
          sum by (instance, aztec_error_type) (
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1h]))
              - on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1d] offset 1h))
            ) > 0
            or
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1h]))
              and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              (
                min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1h]))
                < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1d] offset 1h))
              )
            )
            or
            (
              (
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1h]))
                unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1d] offset 1h))
              )
              and on (instance) count by (instance) (last_over_time(aztec_sequencer_checkpoint_precheck_failed_count{aztec_error_type=~"insufficient_publisher_balance|no_peers"}[1d] offset 1h))
            )
          ) > 0
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "Proposal slot skipped: {{ $labels.aztec_error_type }} ({{ $labels.instance }})"
          description: "The node skipped one or more of its proposal slots in the last hour (reason: {{ $labels.aztec_error_type }}). insufficient_publisher_balance: no publisher could pay for the proposal, so top up a publisher account. no_peers: the node had too few peers, so check its P2P connectivity. See the 'Skipped proposals (24h)' panel."

      - alert: AztecFailedReexecution
        # All nodes re-execute; sustained failures mean the node cannot validate blocks.
        # Restart-safe check for new failures in the last hour. The node exports these counters
        # as gauges that reset to 0 on a restart, and a restart also gives every series a new
        # exported_instance (the node ignores a pinned service.instance.id). Each counter is
        # first grouped by the node's own labels and exported_instance, so a label that the
        # collector or Prometheus adds or changes does not split a counter. Per group, with
        # L = latest value in the last hour, O = latest value in the day before that hour,
        # M = lowest value in the last hour:
        #  1. L - O > 0: new failures in the same process (also across a scrape gap or an
        #     export pause).
        #  2. M < O: the count went down, which is a restart that kept the labels (a future
        #     node that honours a pinned instance id).
        #  3. A group with no value in the day before counts: a new label value (the node labels each failure with the block proposer),
        #     or a new exported_instance after a restart. This counts only if the node sent
        #     this metric in that day (a running node has a zero series of it once its
        #     initial archiver sync ends), so a fresh Prometheus does not count old values
        #     as new.
        # Accepted gaps: a restart that keeps the labels and comes back with exactly the old
        # count is missed. In the first hour of a fresh Prometheus or after an instance
        # rename, a first failure on a new group is missed (later ones are counted). After
        # more than a day without this metric, a failure in the first minutes after it
        # returns can be missed (AztecNodeDown covers the outage itself).
        expr: |
          sum by (instance) (
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1h]))
              - on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1d] offset 1h))
            ) > 0
            or
            (
              max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1h]))
              and on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
              (
                min by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (min_over_time(aztec_validator_failed_reexecution_count[1h]))
                < on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1d] offset 1h))
              )
            )
            or
            (
              (
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1h]))
                unless on (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope)
                max by (instance, exported_instance, aztec_error_type, aztec_is_committee_member, aztec_status, aztec_block_proposer, aztec_l1_tx_scope) (last_over_time(aztec_validator_failed_reexecution_count[1d] offset 1h))
              )
              and on (instance) count by (instance) (last_over_time(aztec_validator_failed_reexecution_count[1d] offset 1h))
            )
          ) > 0
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "Failed block re-executions ({{ $labels.instance }})"
          description: "The node failed to re-execute one or more blocks in the last hour. All nodes re-execute blocks; sustained failures mean the node cannot validate the chain. Review logs and resource pressure."

  - name: aztec-costs
    rules:
      - alert: AztecPublisherCannotAffordProposal
        # aztec_l1_publisher_sends_affordable = proposals a publisher's balance pays for at
        # current L1 fees; it reads 0 while the node backs the publisher off after an
        # insufficient-funds rejection. This alert covers the case that no publisher of the node
        # can pay. A validator sends only with the publishers in its keystore entry: a single
        # empty publisher gives AztecPublisherBalanceLow, and a slot lost to it gives
        # AztecProposalSkipped. Prover publishers have their own alert below.
        expr: max by (instance) (aztec_l1_publisher_sends_affordable{aztec_l1_tx_scope="sequencer"}) < 1
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "No publisher can afford a proposal ({{ $labels.instance }})"
          description: "No publisher of this node can pay for a proposal at current L1 fees, or the node has backed them off for up to 5 minutes after an insufficient-funds rejection. The node can skip its proposal slots until L1 fees fall or you top up a publisher account."

      - alert: AztecPublisherBalanceLow
        # Per publisher, fee-aware in place of a fixed ETH amount: an L1 gas spike lowers the
        # count. It also stays active at a count of 0. Alertmanager holds it back while
        # AztecPublisherCannotAffordProposal fires for the node.
        expr: |
          min by (instance, aztec_address_sender) (aztec_l1_publisher_sends_affordable{aztec_l1_tx_scope="sequencer"}) < 20
        for: 15m
        labels:
          severity: warning
        annotations:
          summary: "Publisher can pay for only {{ $value }} more proposals ({{ $labels.instance }})"
          description: "Publisher {{ $labels.aztec_address_sender }} can pay for only {{ $value }} more proposals at current L1 fees. Top up the publisher account. An L1 gas spike reduces this number."

      - alert: AztecProverCannotAffordProof
        # Prover publishers pay for epoch proofs, not for proposals.
        expr: max by (instance) (aztec_l1_publisher_sends_affordable{aztec_l1_tx_scope="prover"}) < 1
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "No prover publisher can afford an epoch proof ({{ $labels.instance }})"
          description: "No prover publisher of this node can pay for an epoch proof at current L1 fees, or the node has backed them off for up to 5 minutes after an insufficient-funds rejection. Finished proofs can expire before they reach L1. Top up a prover publisher account."

      - alert: AztecPublisherMetricsMissing
        # The balance alerts above depend on a metric from v6.0.0. If a scraped node does not
        # report it, they are silent. The metric starts after the initial sync, which can take
        # 30 minutes or more. This is also the only alert for a node that is stuck in its initial
        # sync. After the first price the node repeats the last value, so a later loss of the L1
        # fees is not visible here. A node that reports no metrics at all is AztecNodeMetricsMissing instead.
        expr: |
          up{job="aztec-node"} == 1
          and on (instance) (nodejs_eventloop_delay_p90_nanoseconds or aztec_archiver_block_height)
          unless on (instance) aztec_l1_publisher_sends_affordable
        for: 1h
        labels:
          severity: warning
        annotations:
          summary: "Publisher balance not reported ({{ $labels.instance }})"
          description: "The node runs but does not report aztec_l1_publisher_sends_affordable, so the publisher balance alerts cannot fire. Possible causes: the initial sync still runs or is stuck (check the node log and the L1 RPC), the node is older than v6.0.0, or it has not yet read L1 fees. A node that runs neither a sequencer nor a prover (for example a plain full node) has no publisher and also triggers this alert."

      - alert: AztecBlobTxFailures
        # Sustained blob tx failures = proposals are not landing on L1.
        # Cumulative gauge: use the 15m offset delta, not increase().
        expr: |
          sum by (instance) (aztec_l1_publisher_blob_tx_failure)
          - sum by (instance) (aztec_l1_publisher_blob_tx_failure offset 15m) > 0
        for: 5m
        labels:
          severity: warning
        annotations:
          summary: "Blob transaction failures ({{ $labels.instance }})"
          description: "The node recorded blob transaction failures in the last 15 minutes. Proposals may not be landing on L1. Check L1 RPC, the blob-capable beacon endpoint, gas pricing, and the publisher balance."

  - name: aztec-slashing
    rules:
      - alert: AztecSlashVotesAgainstValidator
        # Votes against a committee position held by one of this node's validators in the
        # current slashing round. The slash executes when a position reaches the quorum.
        # The node does not count votes cast while it is offline, so this is a floor.
        expr: max by (instance) (aztec_slasher_own_validator_current_round_votes_max) > 0
        for: 5m
        labels:
          severity: critical
        annotations:
          summary: "{{ $value }} of {{ with printf \"max(aztec_slasher_quorum_size{instance=%q})\" $labels.instance | query }}{{ . | first | value }}{{ else }}?{{ end }} slash votes against your validator in this round ({{ $labels.instance }})"
          description: "{{ $value }} of {{ with printf \"max(aztec_slasher_quorum_size{instance=%q})\" $labels.instance | query }}{{ . | first | value }}{{ else }}?{{ end }} votes needed to slash one of your validators are cast in the current slashing round. Find the cause now: check missed attestations and proposals, and the node logs for 'targeted by slashing vote'. The count resets every round: a resolved message does not cancel a slash."

      - alert: AztecSlashQuorumReached
        # The vote count resets to 0 at the end of the round, but the slash executes later: about
        # 3 days on mainnet, about 5 hours on testnet. This keeps the pending slash visible. The
        # node exports no veto metric, so the alert also stays on for 3 days after a veto. A node
        # that restarts during the round counts only later votes and can miss the quorum.
        # AztecSlashVotesAgainstValidator is not held back: votes in a later round are new.
        expr: |
          max_over_time((
            max by (instance) (aztec_slasher_own_validator_current_round_votes_max)
            >= max by (instance) (aztec_slasher_quorum_size)
          )[3d:1m])
        labels:
          severity: critical
        annotations:
          summary: "Slash pending: {{ $value }} votes in one round, quorum reached ({{ $labels.instance }})"
          description: "The votes against one of your validators reached the quorum. The slash executes about 3 days after the round on mainnet (about 5 hours on testnet), unless it is vetoed. Check slashveto.me and find the cause in the node logs. This alert stays on for 3 days, also after a veto or an execution."

      - alert: AztecValidatorSlashed
        # Executed Slashed events against this node's validators. The counter starts at 0;
        # increase() survives a node restart that resets it.
        expr: sum by (instance) (increase(aztec_slasher_own_validator_slashed_count[1h])) > 0
        for: 1m
        labels:
          severity: critical
        annotations:
          summary: "Validator slashed ({{ $labels.instance }})"
          description: "One of your validators was slashed in the last hour. A validator whose stake falls below the ejection threshold is removed from the set. Check the stake and status of your attesters, and the node logs for 'was slashed'."

  - name: aztec-server-health
    rules:
      - alert: AztecHighCpu
        # process_cpu_utilization is a 0..1 ratio (OTEL); compare directly, do not rate().
        expr: avg by (instance) (process_cpu_utilization{process_cpu_state="user"}) > 0.7
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "High CPU ({{ $labels.instance }})"
          description: "User CPU utilization above 0.7 (of all cores) for 10 minutes. A CPU-saturated node can miss duties. Node load is flat with attester count and scales with the number of nodes, so review per-node sizing."

      - alert: AztecHighMemory
        # system_memory_utilization carries a system_memory_state label (used/free).
        expr: avg by (instance) (system_memory_utilization{system_memory_state="used"}) > 0.9
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "High memory ({{ $labels.instance }})"
          description: "Used memory above 90% for 10 minutes. Risk of out-of-memory kills. Review host sizing and any memory growth trend."

      - alert: AztecHighProcessingLag
        # nodejs event-loop p90 in nanoseconds; 0.2s p90 means the process is saturated.
        expr: avg by (instance) (nodejs_eventloop_delay_p90_nanoseconds) / 1e6 > 200
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "High processing lag ({{ $labels.instance }})"
          description: "Event-loop p90 delay above 200ms for 10 minutes. The process is CPU-bound and may miss duties. Investigate CPU pressure and host sizing."

      - alert: AztecLowHealthyPeers
        # Too few healthy peers degrades gossip and attestation propagation.
        expr: aztec_peer_manager_healthy_peer_count_peers < 5
        for: 10m
        labels:
          severity: warning
        annotations:
          summary: "Low healthy peer count ({{ $labels.instance }})"
          description: "Fewer than 5 healthy peers for 10 minutes. Gossip and attestation propagation degrade with too few peers. Check networking, the P2P port forwarding/firewall, and the bootnode list."

  - name: aztec-correctness
    rules:
      - alert: AztecWorldStateCriticalError
        # Any world-state critical error is serious and can lead to chain divergence.
        # Cumulative gauge: use the 5m offset delta, not increase().
        expr: |
          sum by (instance) (aztec_world_state_critical_error_count)
          - sum by (instance) (aztec_world_state_critical_error_count offset 5m) > 0
        for: 0m
        labels:
          severity: critical
        annotations:
          summary: "World-state critical error ({{ $labels.instance }})"
          description: "The world-state recorded a critical error. This can lead to divergence from the canonical chain. Capture logs and review the node's state; a resync may be required."

      - alert: AztecHaSignerSlashingProtectionTriggered
        # The signer refused a signature that conflicts with one already made for the same duty.
        # In a high-availability pair this is normal for proposals and slashing votes: both nodes
        # can build different content for one slot, and the slower one is refused. Use the
        # negative matcher: the zero-value series has no duty label.
        # Cumulative gauge: use the 15m offset delta, not increase().
        expr: |
          sum by (instance) (aztec_ha_signer_slashing_protection_count{aztec_ha_signer_duty_type!~"BLOCK_PROPOSAL|CHECKPOINT_PROPOSAL|SLASHING_VOTE"})
          - sum by (instance) (aztec_ha_signer_slashing_protection_count{aztec_ha_signer_duty_type!~"BLOCK_PROPOSAL|CHECKPOINT_PROPOSAL|SLASHING_VOTE"} offset 15m) > 0
        for: 0m
        labels:
          severity: warning
        annotations:
          summary: "Conflicting signature blocked ({{ $labels.instance }})"
          description: "In the last 15 minutes the signer refused an attestation or a governance vote, because the same duty was already signed with different data. The conflicting signature was not made. In a high-availability pair, check that both nodes have the same configuration."
ALERTS_EOF
}
write_alertmanager_yml() { cat > "$1" <<'AM_EOF'
# Alertmanager configuration for delivering the Aztec node alerts to Telegram.
#
# This routes the alerts defined in alerts.yaml to a Telegram chat using
# Alertmanager's built-in Telegram receiver. There is no custom bot code and no extra
# service to maintain beyond Alertmanager itself. You run your own bot and your own
# Alertmanager; nothing connects to any external or Foundation-run service.
#
# alerts.yaml (loaded by Prometheus) stays the source of truth for the alert rules.
# Alertmanager only decides how those alerts are grouped, throttled, and delivered.
#
# Fill in the two placeholders below before use:
#   - bot_token: the token @BotFather gives you when you create a bot.
#   - chat_id:   the numeric ID of the chat/channel to send to.
# Menu option 3 of aztec-monitoring.sh fills in both values and sends a test message.

global:
  resolve_timeout: 5m

route:
  receiver: telegram
  group_by: ["alertname"]
  group_wait: 30s
  group_interval: 5m
  repeat_interval: 4h

# One cause, one alert: while no publisher of a node can afford a proposal, the slots that
# node skips for that reason add no new information, so that skip alert is held back.
# Skips for other reasons (no_peers) still alert. A skip alert can still arrive after the
# top-up resolves the balance alert: it reports a slot lost in the last hour.
inhibit_rules:
  - source_matchers: ['alertname="AztecPublisherCannotAffordProposal"']
    target_matchers: ['alertname="AztecProposalSkipped"', 'aztec_error_type="insufficient_publisher_balance"']
    equal: ["instance"]
  # The balance warning adds nothing while no publisher of the node can pay.
  - source_matchers: ['alertname="AztecPublisherCannotAffordProposal"']
    target_matchers: ['alertname="AztecPublisherBalanceLow"']
    equal: ["instance"]
  # When a node sends no metrics, its last values stay flat for a few minutes. The
  # block-height alerts then name a wrong cause, so they are held back.
  - source_matchers: ['alertname="AztecNodeMetricsMissing"']
    target_matchers: ['alertname=~"AztecNoNewBlocks|AztecNotSynced|AztecL1RpcStuck"']
    equal: ["instance"]

receivers:
  - name: telegram
    telegram_configs:
      - bot_token: "REPLACE_WITH_YOUR_BOT_TOKEN"   # from @BotFather
        # Replace with your numeric chat_id (integer, no quotes). The value below is a
        # placeholder that lets the config validate; it will not reach your chat until
        # you set your real chat_id.
        chat_id: 123456789
        api_url: "https://api.telegram.org"
        parse_mode: HTML
        send_resolved: true
        # Concise, glanceable message: one compact block per alert in the group.
        # Iterate over .Alerts and use per-alert .Labels / .Annotations — NOT
        # .CommonLabels / .CommonAnnotations, which only carry fields identical across
        # every alert in the group, so per-alert fields (node, summary) would render blank
        # when grouped alerts differ. Emoji: critical -> red, warning -> yellow,
        # resolved -> check. Full remediation guidance lives in the guide's alert reference.
        message: |
          {{ range .Alerts }}{{ if eq .Status "resolved" }}✅ <b>RESOLVED:</b> {{ else if eq .Labels.severity "critical" }}🔴 <b>FIRING:</b> {{ else if eq .Labels.severity "warning" }}🟡 <b>FIRING:</b> {{ else }}🔴 <b>FIRING:</b> {{ end }}<b>{{ .Labels.alertname }}</b>
          <b>Severity:</b> {{ .Labels.severity }}{{ if .Labels.instance }}
          <b>Node:</b> <code>{{ .Labels.instance }}</code>{{ end }}{{ if .Labels.aztec_address_sender }}
          <b>Publisher:</b> <code>{{ .Labels.aztec_address_sender }}</code>{{ end }}
          {{ .Annotations.summary }}
          {{ end }}
AM_EOF
}

# ---- stack file writers ----
write_collector_config() { cat > "$1" <<'OTEL_EOF'
receivers:
  otlp:
    protocols:
      grpc:
        endpoint: 0.0.0.0:4317
      http:
        endpoint: 0.0.0.0:4318
exporters:
  prometheus:
    endpoint: 0.0.0.0:8889
processors:
  batch: {}
service:
  pipelines:
    metrics:
      receivers: [otlp]
      processors: [batch]
      exporters: [prometheus]
OTEL_EOF
}

write_monitoring_compose() { cat > "$1" <<'MC_EOF'
services:
  grafana:
    image: grafana/grafana:11.4.0
    container_name: aztec-grafana
    ports: ["3000:3000"]
    environment:
      - GF_SECURITY_ADMIN_USER=admin
      - GF_SECURITY_ADMIN_PASSWORD=admin
      - GF_USERS_ALLOW_SIGN_UP=false
    volumes:
      - grafana-data:/var/lib/grafana
      - ./grafana-provisioning:/etc/grafana/provisioning
      - ./dashboards:/var/lib/grafana/dashboards
    networks: [monitoring]
    restart: unless-stopped
  prometheus:
    image: prom/prometheus:v3.0.1
    container_name: aztec-prometheus
    ports: ["9090:9090"]
    command:
      - "--config.file=/etc/prometheus/prometheus.yml"
      - "--storage.tsdb.path=/prometheus"
      - "--storage.tsdb.retention.time=15d"
      - "--web.enable-lifecycle"
    volumes:
      - ./prometheus/prometheus.yml:/etc/prometheus/prometheus.yml:ro
      - ./prometheus/rules:/etc/prometheus/rules:ro
      - prometheus-data:/prometheus
    networks: [monitoring]
    restart: unless-stopped
  alertmanager:
    image: prom/alertmanager:v0.35.1
    container_name: aztec-alertmanager
    ports: ["9093:9093"]
    volumes:
      - ./alertmanager.yml:/etc/alertmanager/alertmanager.yml:ro
    networks: [monitoring]
    restart: unless-stopped
networks:
  monitoring:
    driver: bridge
volumes:
  grafana-data:
  prometheus-data:
MC_EOF
}

write_prometheus_yml() { # $1=path $2=nodes-string (";"-joined "endpoint|label")
  # One aztec-node job with one static_configs block per node. Each block sets a
  # target-level `instance` label (labels: { instance: <label> }); with the default
  # honor_labels=false, that pins the dashboard series while the node's generated
  # service.instance.id is preserved as exported_instance. Verified against live v5 and v6 nodes.
  local _path="$1" _nodes="$2" _blocks="" _ep _lb _oldifs
  _oldifs="$IFS"; IFS=';'
  for _n in $_nodes; do
    [ -z "$_n" ] && continue
    _ep="${_n%%|*}"; _lb="${_n#*|}"
    if [ -n "$_lb" ]; then
      _blocks="${_blocks}
      - targets: [\"${_ep}\"]
        labels:
          instance: \"${_lb}\""
    else
      _blocks="${_blocks}
      - targets: [\"${_ep}\"]"
    fi
  done
  IFS="$_oldifs"
  # Heredoc is UNQUOTED so ${_blocks} interpolates; _blocks holds only quotes/newlines
  # (no $ or backticks), so it is safe to expand here.
  cat > "$_path" <<PROM_EOF
global:
  scrape_interval: 15s
  evaluation_interval: 15s
rule_files:
  - "/etc/prometheus/rules/*.yml"
  - "/etc/prometheus/rules/*.yaml"
alerting:
  alertmanagers:
    - static_configs:
        - targets: ["alertmanager:9093"]
scrape_configs:
  - job_name: "prometheus"
    static_configs:
      - targets: ["localhost:9090"]
  - job_name: "aztec-node"
    metrics_path: /metrics
    static_configs:${_blocks}
PROM_EOF
}

write_grafana_provisioning() { # $1=monitoring dir root
  mkdir -p "$1/grafana-provisioning/datasources" "$1/grafana-provisioning/dashboards" "$1/dashboards"
  cat > "$1/grafana-provisioning/datasources/prometheus.yml" <<'DS_EOF'
apiVersion: 1
datasources:
  - name: Prometheus
    uid: aztec-prometheus
    type: prometheus
    access: proxy
    url: http://prometheus:9090
    isDefault: true
    editable: true
DS_EOF
  cat > "$1/grafana-provisioning/dashboards/dashboards.yml" <<'DP_EOF'
apiVersion: 1
providers:
  - name: aztec
    orgId: 1
    folder: ""
    type: file
    disableDeletion: false
    editable: true
    options:
      path: /var/lib/grafana/dashboards
DP_EOF
  write_dashboard_json "$1/dashboards/aztec-v5-operator.json"
  sed_inplace 's/${DS_PROMETHEUS}/aztec-prometheus/g' "$1/dashboards/aztec-v5-operator.json"
}

# ---- preflight ----
have_cmd() { command -v "$1" >/dev/null 2>&1; }

require_docker() {
  if ! have_cmd docker; then
    c_red "Docker is not installed."
    if [ "$OS" = "macos" ]; then
      info "Install Docker Desktop: https://www.docker.com/products/docker-desktop/"
    else
      info "Install Docker Engine + the compose plugin for your distro, then re-run."
    fi
    return 1
  fi
  if ! docker compose version >/dev/null 2>&1; then
    c_red "The 'docker compose' plugin is not available."
    info "Install the Docker Compose v2 plugin, then re-run."
    return 1
  fi
  if ! docker info >/dev/null 2>&1; then
    c_red "Docker is installed but not running."
    [ "$OS" = "macos" ] && info "Start Docker Desktop and wait until it is ready."
    return 1
  fi
  return 0
}

# endpoint_up <host:port> — true if /metrics returns aztec_ series.
endpoint_up() {
  curl -fsS --max-time 8 "http://$1/metrics" 2>/dev/null | grep -q '^aztec_'
}

# wait_for_endpoint <host:port> <max tries> <seconds between tries> — poll endpoint_up
# until it answers; 0 on success, 1 on timeout. A keep-alive note lands every ~30s of
# sleep (every ceil(30/$3) tries) so a slow node restart does not read as a hang.
# Interval 0 would divide by zero, so it falls back to every 30 tries. No arrays (bash 3.2).
wait_for_endpoint() {
  local _ep="$1" _tries="$2" _sleep="$3" _i=0 _every
  # Malformed args must not abort under the runtime set -e (sleep '') or skip the
  # poll entirely (a test -lt error evaluates false): normalize instead.
  [ "$_tries" -gt 0 ] 2>/dev/null || _tries=1
  if [ "$_sleep" -gt 0 ] 2>/dev/null; then _every=$(( (30 + _sleep - 1) / _sleep )); else _every=30; _sleep=0; fi
  while [ "$_i" -lt "$_tries" ]; do
    endpoint_up "$_ep" && return 0
    _i=$((_i+1))
    if [ "$_i" -lt "$_tries" ]; then
      sleep "$_sleep"
      [ $((_i % _every)) -eq 0 ] && info "Still waiting — a restarting node can take several minutes to serve metrics..."
    fi
  done
  return 1
}

# ---- telegram ----
tg_extract_chat_id() { # $1=getUpdates json body -> prints chat.id or empty
  if have_cmd python3; then
    printf '%s' "$1" | python3 -c 'import json,sys
try:
    d=json.load(sys.stdin); r=d.get("result",[])
    print(r[-1]["message"]["chat"]["id"] if r else "")
except Exception:
    print("")'
  else
    printf '%s' "$1" | grep -o '"chat":{"id":[0-9-]*' | head -1 | grep -o '[0-9-]*$'
  fi
}

tg_get_me() { curl -fsS --max-time 10 "https://api.telegram.org/bot$1/getMe" 2>/dev/null | grep -q '"ok":true'; }
tg_get_updates() { curl -fsS --max-time 10 "https://api.telegram.org/bot$1/getUpdates" 2>/dev/null || printf ''; }
tg_webhook_url() { curl -fsS --max-time 10 "https://api.telegram.org/bot$1/getWebhookInfo" 2>/dev/null | grep -o '"url":"[^"]*"' | head -1 | sed 's/"url":"//; s/"$//'; }
tg_delete_webhook() { curl -fsS --max-time 10 "https://api.telegram.org/bot$1/deleteWebhook" >/dev/null 2>&1; }

tg_write_creds() { # $1=am.yml $2=token $3=chat_id ; replaces the template placeholders
  sed_inplace "s|REPLACE_WITH_YOUR_BOT_TOKEN|$2|" "$1" || return 1
  sed_inplace "s|chat_id: 123456789|chat_id: $3|" "$1" || return 1
  chmod 600 "$1" 2>/dev/null || true
  am_grant_read "$1"
}

# The alertmanager image runs as user 65534 (nobody), so the mode-600 credentials file
# must stay readable for that user: owned by 65534 when run as root, else a read ACL.
# Docker Desktop (macOS) maps bind-mount ownership itself.
am_grant_read() { # $1=am.yml
  [ "$OS" = "linux" ] || return 0
  if [ "$(stat -c %u "$1" 2>/dev/null)" = 65534 ]; then return 0; fi
  if [ "$(id -u)" -eq 0 ] && chown 65534:65534 "$1" 2>/dev/null; then return 0; fi
  if have_cmd setfacl && setfacl -m u:65534:r "$1" 2>/dev/null; then return 0; fi
  case "$(stat -c %a "$1" 2>/dev/null)" in *[4567]) return 0 ;; esac
  c_yellow "Alertmanager runs as user 65534 and cannot read $1. Fix it with: $(am_fix_cmd "$1")"
}

# A non-root operator must keep owning the file (re-runs rewrite it), so the fix is a
# read ACL for 65534; root can hand the file to 65534.
am_fix_cmd() { # $1=am.yml
  if [ "$(id -u)" -eq 0 ]; then printf 'chown 65534:65534 %s' "$1"
  elif have_cmd setfacl; then printf 'sudo setfacl -m u:65534:r %s' "$1"
  else printf 'install the acl package of your distribution (for example sudo apt-get install acl), then sudo setfacl -m u:65534:r %s' "$1"
  fi
}

# Writes must not fail half-way (sed_inplace leaves the old file) or report success
# while the file keeps its old content, so check before any prompt or write.
am_require_writable() { # $1=am.yml
  if [ -e "$1" ] && { [ ! -r "$1" ] || [ ! -w "$1" ]; }; then
    c_red "Cannot update $1: this user cannot read and write it (for example after a chown to 65534)."
    info "  Fix it with: sudo chown $(id -u):$(id -g) $1, then $(am_fix_cmd "$1") — then re-run this option."
    return 1
  fi
}

# A Telegram test sent straight to the Bot API proves only the bot settings, so it runs
# only while Alertmanager answers; otherwise its success line would hide a dead alert path.
report_alert_delivery() { # $1=am.yml ; 0 when Alertmanager runs
  local _tok _cid _tg_ok _j
  if ! am_check_running "$1"; then
    if [ "${TELEGRAM_CONFIGURED:-no}" = "yes" ]; then
      c_yellow "Skipped the Telegram test: no alert can reach Telegram until Alertmanager runs."
    fi
    return 1
  fi
  c_green "Alertmanager is running."
  [ "${TELEGRAM_CONFIGURED:-no}" = "yes" ] || return 0
  info "Firing a Telegram test alert..."
  _tok="$(am_read_token "$1")"
  _cid="$(am_read_chat_id "$1")"
  if [ -n "$_tok" ] && [ -n "$_cid" ] && [ "$_tok" != "REPLACE_WITH_YOUR_BOT_TOKEN" ]; then
    # retry a few times — a transient network blip should not read as "failed".
    _tg_ok=0; _j=0
    while [ "$_j" -lt 3 ]; do
      if tg_send_test "$_tok" "$_cid"; then _tg_ok=1; break; fi
      _j=$((_j+1)); sleep 3
    done
    if [ "$_tg_ok" -eq 1 ]; then
      c_green "Test message sent to Telegram."
    else
      c_yellow "Could not send a Telegram test message. The token and chat id are saved; check this machine can reach api.telegram.org, then re-test with menu option 3."
    fi
  fi
  return 0
}

# A crash-looping Alertmanager delivers no alert at all, and nothing else reports it.
am_check_running() { # $1=am.yml ; 0 when Alertmanager answers its readiness endpoint
  local _k=0
  while [ "$_k" -lt 7 ]; do
    curl -fsS --max-time 4 http://localhost:9093/-/ready >/dev/null 2>&1 && return 0
    _k=$((_k+1)); sleep 3
  done
  c_red "Alertmanager is not running, so no alert reaches Telegram. Its last log lines:"
  docker logs --tail 3 aztec-alertmanager 2>&1 | sed 's/^/    /'
  info "  If a line says 'permission denied': $(am_fix_cmd "$1") && docker restart aztec-alertmanager"
  return 1
}

# Read the live values back out of alertmanager.yml. Match only the real config lines
# (leading whitespace), not the comment lines that also contain the words
# bot_token / chat_id. chat_id may be negative (group chats). Print nothing — and do
# not fail under set -e/pipefail — when the file or the line is missing.
am_read_token() { # $1=am.yml
  [ -f "$1" ] || return 0
  # sed -n/p: an unrecognized line must yield nothing, never pass through as the whole
  # line. Hand-edited files can have the token unquoted or in single quotes, and the two
  # keys in either order.
  sed -nE "s/^[- ]*bot_token:[[:space:]]*[\"']?([A-Za-z0-9:_-]+)[\"']?([[:space:]].*)?\$/\1/p" "$1" | head -1 || true
}
am_read_chat_id() { # $1=am.yml
  [ -f "$1" ] || return 0
  sed -nE 's/^[- ]*chat_id:[[:space:]]*(-?[0-9]+)([[:space:]].*)?$/\1/p' "$1" | head -1 || true
}

# Refresh alertmanager.yml from the embedded template without losing configured
# Telegram credentials: template changes still propagate on re-apply, but a real
# token/chat_id already in the file must survive (tg_write_creds keeps the 600 mode).
rewrite_alertmanager_preserving_creds() { # $1=am.yml
  local _amt _amc
  am_require_writable "$1" || return 1
  _amt="$(am_read_token "$1")"
  _amc="$(am_read_chat_id "$1")"
  write_alertmanager_yml "$1"
  am_grant_read "$1"
  # am_read_token and am_read_chat_id return only characters that are safe in the sed of
  # tg_write_creds.
  [ "$_amt" != "REPLACE_WITH_YOUR_BOT_TOKEN" ] || _amt=""
  if [ -n "$_amt" ] && [ -n "$_amc" ]; then
    tg_write_creds "$1" "$_amt" "$_amc"
  elif [ "${TELEGRAM_CONFIGURED:-no}" = "yes" ]; then
    # Never replace working settings with the placeholder in silence. The caller offers
    # the Telegram setup again when the state is not "yes".
    c_red "No usable Telegram token and chat id found in $1, so Telegram alerts are off. Set them up again now."
    state_set TELEGRAM_CONFIGURED "no"
  fi
}

tg_send_test() { # $1=token $2=chat_id
  curl -fsS --max-time 12 -X POST "https://api.telegram.org/bot$1/sendMessage" \
    --data-urlencode "chat_id=$2" \
    --data-urlencode "text=Aztec monitoring: Telegram configured successfully." >/dev/null 2>&1
}

configure_telegram() { # $1=path to alertmanager.yml
  local _am="$1" _tok _wh _yn _chat _n _manual
  am_require_writable "$_am" || return 1
  printf '\n'
  header "Set up Telegram alerts"
  info "You need a bot token and your chat id. If you do not have a bot yet:"
  info "  1. In Telegram, open @BotFather and send /newbot"
  info "  2. Follow the prompts (a display name, then a username ending in 'bot')"
  info "  3. BotFather replies with a bot TOKEN — copy it"
  info "  4. Open your new bot and press Start (or send /start) so it can message you"
  printf 'Telegram bot token (from @BotFather): '; read -r _tok
  if ! tg_get_me "$_tok"; then c_red "Token rejected by Telegram (getMe failed). Check you copied the whole token."; return 1; fi
  c_green "Token valid."
  info "In Telegram, open THIS bot and press Start (or send /start) if you have not already,"
  info "then send it any message. This is required before it can message you. Press Enter when done."
  read -r _
  _wh="$(tg_webhook_url "$_tok")"
  if [ -n "$_wh" ]; then
    c_yellow "A webhook is set ($_wh); getUpdates will be empty until it is removed."
    printf 'Delete the webhook now? [y/N]: '; read -r _yn
    case "$_yn" in y|Y) tg_delete_webhook "$_tok"; info "Webhook deleted. Send your bot another message, then press Enter."; read -r _ ;; esac
  fi
  _chat=""; _n=0
  while [ "$_n" -lt 3 ]; do
    _chat="$(tg_extract_chat_id "$(tg_get_updates "$_tok")")"
    [ -n "$_chat" ] && break
    c_yellow "No chat id yet. Make sure you pressed Start and sent a message."
    printf 'Press Enter to retry (or type the chat id manually): '; read -r _manual
    [ -n "$_manual" ] && { _chat="$_manual"; break; }
    _n=$((_n+1))
  done
  if [ -z "$_chat" ]; then c_red "Could not determine chat id."; return 1; fi
  case "${_chat#-}" in ''|0*|*[!0-9]*) c_red "The chat id must be a number, for example 123456789 or -1001234567890. Alertmanager does not accept @names."; return 1 ;; esac
  info "Using chat id: $_chat"
  # A fresh template: tg_write_creds only replaces placeholders, so an earlier token
  # would otherwise stay in place.
  write_alertmanager_yml "$_am"
  if ! tg_write_creds "$_am" "$_tok" "$_chat"; then c_red "Could not write the Telegram settings to $_am."; return 1; fi
  state_set TELEGRAM_CONFIGURED "yes"
  c_green "Telegram credentials written."
}

# ---- node-side ----

detect_node_service() { # $1=compose path -> prints service whose image looks like aztec, else first service
  if have_cmd python3; then
    python3 - "$1" <<'PY'
import sys
try:
    import yaml
except Exception:
    yaml=None
path=sys.argv[1]; name=""
if yaml:
    try:
        d=yaml.safe_load(open(path)) or {}
    except Exception:
        d={}
    svcs=d.get("services",{}) or {}
    for n,s in svcs.items():
        if "aztec" in str((s or {}).get("image","")).lower():
            name=n; break
    if not name and svcs:
        name=list(svcs.keys())[0]
print(name)
PY
  else
    # Fallback when python3 is unavailable. Service keys are indented under
    # "services:"; grab the first one. Skip blank/comment lines. Prefer a
    # service whose following lines reference an aztec image, else the first.
    awk '
      /^[[:space:]]*#/ { next }
      /^services:[[:space:]]*$/ { f=1; next }
      f && /^[^[:space:]]/ { exit }                      # left the services block
      f && /^[[:space:]]+[A-Za-z0-9_.-]+:[[:space:]]*$/ { # a service key
        line=$0; sub(/:[[:space:]]*$/,"",line); sub(/^[[:space:]]+/,"",line)
        if (first=="") first=line
        cur=line; next
      }
      f && cur!="" && tolower($0) ~ /image:.*aztec/ { print cur; done=1; exit }
      END { if (!done && first!="") print first }
    ' "$1"
  fi
}

detect_node_networks() { # $1=compose path $2=node_service -> prints network name(s) the node service is on (first is what we attach the collector to); empty = default network
  have_cmd python3 || return 0
  python3 - "$1" "$2" <<'PY'
import sys
try:
    import yaml
except Exception:
    yaml=None
path=sys.argv[1]; svc=sys.argv[2]; nets=[]
if yaml:
    try:
        d=yaml.safe_load(open(path)) or {}
    except Exception:
        d={}
    s=((d.get("services",{}) or {}).get(svc,{}) or {})
    n=s.get("networks")
    if isinstance(n,dict):
        nets=[str(k) for k in n.keys()]
    elif isinstance(n,list):
        # list entries are network names (strings); ignore non-strings defensively
        nets=[str(x) for x in n if isinstance(x,(str,int,float))]
    # if no networks key -> nets stays empty -> signal "use default"
print(" ".join(nets))
PY
}

write_node_override() { # $1=path $2=node_service $3=instance_name $4=node_network (may be empty)
  local _p="$1" _svc="$2" _inst="$3" _net="${4:-}"
  if [ -n "$_net" ]; then
    cat > "$_p" <<OV_EOF
# Added by aztec-monitoring.sh — exposes node metrics via an OpenTelemetry Collector.
# Docker Compose auto-merges this file with your base compose. Remove this file to undo.
services:
  ${_svc}:
    environment:
      - OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=http://otel-collector:4318/v1/metrics
      - OTEL_SERVICE_NAME=aztec-sequencer
      - OTEL_RESOURCE_ATTRIBUTES=service.instance.id=${_inst}
    networks:
      - ${_net}
  otel-collector:
    image: otel/opentelemetry-collector-contrib:latest
    container_name: aztec-otel-collector
    command: ["--config=/etc/otel/config.yaml"]
    volumes:
      - ./otel-collector.yaml:/etc/otel/config.yaml:ro
    ports:
      - "8889:8889"
    networks:
      - ${_net}
    restart: unless-stopped
networks:
  ${_net}:
    external: true
OV_EOF
  else
    cat > "$_p" <<OV_EOF
# Added by aztec-monitoring.sh — exposes node metrics via an OpenTelemetry Collector.
# Docker Compose auto-merges this file with your base compose. Remove this file to undo.
services:
  ${_svc}:
    environment:
      - OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=http://otel-collector:4318/v1/metrics
      - OTEL_SERVICE_NAME=aztec-sequencer
      - OTEL_RESOURCE_ATTRIBUTES=service.instance.id=${_inst}
  otel-collector:
    image: otel/opentelemetry-collector-contrib:latest
    container_name: aztec-otel-collector
    command: ["--config=/etc/otel/config.yaml"]
    volumes:
      - ./otel-collector.yaml:/etc/otel/config.yaml:ro
    ports:
      - "8889:8889"
    restart: unless-stopped
OV_EOF
  fi
}

setup_node() {
  [ "$OS" = "macos" ] && { c_yellow "Option 1 is for your Linux Aztec node, not this machine."; return 1; }
  require_docker || return 1
  state_load
  local _compose="${NODE_COMPOSE:-}" _dir _svc _net _default_inst _inst _ovr _yn
  if [ -z "$_compose" ]; then
    for c in ./docker-compose.yml ./compose.yml "$HOME/aztec/docker-compose.yml" "$HOME/.aztec/docker-compose.yml"; do
      [ -f "$c" ] && { _compose="$c"; break; }
    done
  fi
  if [ -z "$_compose" ] || [ ! -f "$_compose" ]; then
    printf 'Path to your Aztec node docker-compose.yml (absolute path, e.g. /root/aztec-sequencer/docker-compose.yml): '; read -r _compose
    case "$_compose" in
      "~/"*) _compose="$HOME/${_compose#\~/}" ;;
      "~") _compose="$HOME" ;;
    esac
  fi
  [ -f "$_compose" ] || { c_red "No compose file at: $_compose"; return 1; }
  _dir="$(cd "$(dirname "$_compose")" && pwd)"
  _svc="$(detect_node_service "$_compose")"
  [ -n "$_svc" ] || { c_red "Could not find a node service in the compose file."; return 1; }
  info "Node service: $_svc"
  _net="$(detect_node_networks "$_compose" "$_svc" | awk '{print $1}')"
  [ -n "$_net" ] && info "Node network: $_net (collector will join it)"
  # The node's service.instance.id is set below for future-proofing, but current node
  # versions override it with a generated value, so it does not name the dashboard series.
  # The dashboard instance label is pinned on the monitoring side (option 2). No prompt here.
  _inst="${NODE_INSTANCE:-$(hostname 2>/dev/null || echo aztec-node)}"
  _inst="$(printf '%s' "$_inst" | tr -d '\n\r' | tr -c 'A-Za-z0-9._-' '_')"
  write_collector_config "$_dir/otel-collector.yaml"
  _ovr="$_dir/docker-compose.override.yml"
  if [ -f "$_ovr" ]; then
    c_yellow "An override file already exists: $_ovr"
    cp "$_ovr" "$_ovr.bak.$(date +%s 2>/dev/null || echo backup).$$"
    info "Backed it up. This script will overwrite it with the metrics override."
    printf 'Continue? [y/N]: '; read -r _yn; case "$_yn" in y|Y) : ;; *) return 1;; esac
  fi
  write_node_override "$_ovr" "$_svc" "$_inst" "$_net"
  info "----- planned changes (docker-compose.override.yml) -----"
  cat "$_ovr"
  info "---------------------------------------------------------"
  printf 'Apply and restart the node with these changes? [y/N]: '; read -r _yn
  case "$_yn" in y|Y) : ;; *) c_yellow "Aborted; override written but not applied. Remove $_ovr to discard."; return 1;; esac
  if ( cd "$_dir" && docker compose up -d ); then
    state_set NODE_COMPOSE "$_compose"; state_set NODE_INSTANCE "$_inst"
  else
    c_red "docker compose up -d failed. Your override is at $_ovr."
    info "Review 'docker compose -f \"$_compose\" config', check that port 8889 is free, then re-run or remove the override to revert."
    return 1
  fi
  info "Waiting for metrics on localhost:8889 (a node restart can take several minutes)..."
  if wait_for_endpoint "localhost:8889" 60 5; then
    c_green "Metrics are live on localhost:8889/metrics."
    info "Allow your monitoring machine to reach this host on :8889 (private/firewalled, not public)."
    info "The dashboard's node label is set on the monitoring machine (option 2), not here."
  else
    c_yellow "No metrics on :8889 yet — the setup is applied and nothing needs re-running; the node is likely still starting."
    info "Re-check later with: curl -s localhost:8889/metrics | grep -c '^aztec_'  (or menu option 4)."
    info "Only if it stays empty well after the node finishes syncing, check 'docker compose logs otel-collector'."
  fi
}

# ---- monitoring-side ----
# Not "$HOME/aztec-monitoring": that is where a 'git clone' of this repo lands, and the
# stack must not write runtime files (including a creds-filled alertmanager.yml) into a
# git checkout.
MON_DIR_DEFAULT="$HOME/aztec-monitoring-stack"

setup_monitoring() {
  require_docker || return 1
  state_load
  local _dir="${MON_DIR:-$MON_DIR_DEFAULT}" _nodes _in _lb _yn _tok _cid _idx _n_count _choice _first_run=0 _am_ok=1
  # A git checkout of this repo must not become the stack directory: option 2 writes
  # runtime files there, including alertmanager.yml with real credentials, which a
  # 'git pull' or checkout would then fight with. Installs recorded in state keep
  # their directory (moving would orphan a running stack) but get a warning.
  if [ -e "$_dir/.git" ] || [ -f "$_dir/aztec-monitoring.sh" ]; then
    if [ -n "${MON_DIR:-}" ]; then
      c_yellow "Warning: your monitoring stack directory ($_dir) looks like a git checkout of this repo. Consider migrating (uninstall option 5, re-run option 2) so 'git pull' never conflicts with your live credentials."
    else
      c_yellow "$_dir looks like a git checkout of this repo; using $HOME/aztec-monitoring-stack for the stack instead."
      _dir="$HOME/aztec-monitoring-stack"
    fi
  fi
  mkdir -p "$_dir/prometheus/rules"
  # Working node list, seeded from state (with legacy single-node migration).
  _nodes="$(nodes_load_string)"
  # First run = no monitoring stack recorded yet.
  [ -z "${MON_DIR:-}" ] && _first_run=1

  # If there are no nodes yet, require at least the first one before showing the menu.
  if [ -z "$_nodes" ]; then
    header "Add your first Aztec node"
    while [ -z "$_nodes" ]; do
      printf 'Aztec node metrics endpoint (host:port, e.g. <node-ip>:8889): '
      read -r _in || { c_yellow "Cancelled; no changes applied."; return 0; }
      case "$_in" in
        *:*) : ;;
        *) c_yellow "That does not look like host:port (needs a ':'). Try again."; continue ;;
      esac
      case "$_in" in *[\;\|]*) c_yellow "Endpoint may not contain ';' or '|'. Try again."; continue ;; esac
      [ -n "$_in" ] || continue
      printf 'Pin a stable dashboard instance label for this node (optional, e.g. sequencer-1): '; read -r _lb
      [ -n "$_lb" ] && _lb="$(printf '%s' "$_lb" | tr -d '\n\r' | tr -c 'A-Za-z0-9._-' '_')"
      _nodes="$(node_list_append "$_nodes" "$_in" "$_lb")"
    done
  fi

  # Node-management loop.
  while :; do
    printf '\n'
    header "Nodes to monitor"
    node_list_print "$_nodes"
    printf '\n'
    info "  a) Add a node   r) Remove a node   d) Done (apply)   c) Cancel"
    printf 'Choose [a/r/d/c]: '
    read -r _choice || { c_yellow "Cancelled; no changes applied."; return 0; }
    case "$_choice" in
      a|A)
        printf 'Aztec node metrics endpoint (host:port, e.g. <node-ip>:8889): '; read -r _in
        case "$_in" in
          *:*) : ;;
          *) c_yellow "That does not look like host:port (needs a ':'). Not added."; continue ;;
        esac
        case "$_in" in *[\;\|]*) c_yellow "Endpoint may not contain ';' or '|'. Not added."; continue ;; esac
        [ -n "$_in" ] || { c_yellow "Empty endpoint; not added."; continue; }
        if node_list_has_endpoint "$_nodes" "$_in"; then
          c_yellow "This endpoint is already monitored."
          printf 'Add anyway? [y/N]: '; read -r _yn
          case "$_yn" in y|Y) : ;; *) c_yellow "Not added."; continue ;; esac
        fi
        printf 'Pin a stable dashboard instance label (optional, e.g. sequencer-2): '; read -r _lb
        [ -n "$_lb" ] && _lb="$(printf '%s' "$_lb" | tr -d '\n\r' | tr -c 'A-Za-z0-9._-' '_')"
        if node_list_has_label "$_nodes" "$_lb"; then
          c_yellow "Label '$_lb' is already used; two targets with the same instance label will collide on the dashboard."
          printf 'Add anyway? [y/N]: '; read -r _yn
          case "$_yn" in y|Y) : ;; *) c_yellow "Not added."; continue ;; esac
        fi
        _nodes="$(node_list_append "$_nodes" "$_in" "$_lb")"
        c_green "Added."
        ;;
      r|R)
        _n_count="$(node_list_count "$_nodes")"
        if [ "$_n_count" -le 0 ]; then c_yellow "No nodes to remove."; continue; fi
        printf 'Remove which? [1-%s] (or blank to cancel): ' "$_n_count"; read -r _idx
        case "$_idx" in
          ''|*[!0-9]*) c_yellow "Nothing removed."; continue ;;
        esac
        if [ "$_idx" -lt 1 ] || [ "$_idx" -gt "$_n_count" ]; then c_yellow "Out of range; nothing removed."; continue; fi
        _nodes="$(node_list_remove "$_nodes" "$_idx")"
        c_green "Removed."
        ;;
      d|D)
        if [ -z "$_nodes" ]; then c_yellow "You have no nodes; add at least one or cancel."; continue; fi
        break
        ;;
      c|C)
        c_yellow "Cancelled; no changes applied."
        return 0
        ;;
      *) c_yellow "Please choose a, r, d, or c." ;;
    esac
  done

  # Apply. The Alertmanager config goes first: if it cannot be rewritten, nothing changes.
  rewrite_alertmanager_preserving_creds "$_dir/alertmanager.yml" || return 1
  write_monitoring_compose "$_dir/docker-compose.yml"
  write_prometheus_yml "$_dir/prometheus/prometheus.yml" "$_nodes"
  write_alerts_yaml "$_dir/prometheus/rules/alerts.yaml"
  write_grafana_provisioning "$_dir"
  state_set MON_DIR "$_dir"; state_set MON_NODES "$_nodes"
  # Legacy single-node keys are now fully represented by MON_NODES; drop them.
  state_unset NODE_ENDPOINT; state_unset MON_INSTANCE_NAME
  # Offer Telegram on first setup, or later if it is not yet configured.
  if [ "$_first_run" -eq 1 ] || [ "${TELEGRAM_CONFIGURED:-no}" != "yes" ]; then
    printf 'Set up Telegram alerts now? [Y/n]: '; read -r _yn
    case "$_yn" in
      n|N) c_yellow "Skipping Telegram; you can run menu option 3 later." ;;
      *) configure_telegram "$_dir/alertmanager.yml" || c_yellow "Telegram not configured; continuing." ;;
    esac
  fi
  if ( cd "$_dir" && docker compose up -d ); then
    c_green "Stack is up."
    # `up -d` recreates prometheus only if its compose definition changed, not when the
    # mounted prometheus.yml changed. Reload the running config so an edited node list is
    # picked up without a restart; fall back to a forced recreate if the reload signal fails.
    ( cd "$_dir" && docker compose exec -T prometheus kill -HUP 1 ) >/dev/null 2>&1 \
      || ( cd "$_dir" && docker compose up -d --force-recreate prometheus ) >/dev/null 2>&1 || true
    # `up -d` does not notice a changed alertmanager.yml either: without a recreate, new
    # Telegram settings or template changes would not load.
    ( cd "$_dir" && docker compose up -d --force-recreate alertmanager ) >/dev/null 2>&1 || _am_ok=0
    _myip="$(primary_ip)"
    printf '\n'
    header "Open the dashboard"
    info "  - On this machine:        http://localhost:3000"
    if [ -n "$_myip" ]; then
      info "  - From another computer:  http://$_myip:3000   (this machine's IP)"
    fi
    info "  Login: admin / admin  (change the password after first login)."
    info "  Prometheus: http://localhost:9090${_myip:+  (or http://$_myip:9090)}"
    info "  If this is a remote/cloud server, use its public IP, or tunnel with:"
    info "    ssh -L 3000:localhost:3000 <user>@<this-server>   then open http://localhost:3000"
  else
    c_red "docker compose up -d failed in $_dir. Check the compose output above for the cause:"
    info "  - image pull / 'failed to resolve reference' errors: this machine cannot reach docker.io — check network, VPN, and Docker's DNS (try 'docker pull alpine'), then re-run."
    info "  - port conflicts: ports 3000/9090/9093 must be free."
    info "  Nothing is lost — your settings are kept; re-run option 2 and apply once the cause is fixed."
    return 1
  fi
  info "Verifying the node scrape targets (this can take up to ~40s for the first scrape)..."
  _n_total="$(node_list_count "$_nodes")"
  _tgt_ok=0; _up=0; _i=0
  while [ "$_i" -lt 12 ]; do
    _up="$(curl -fsS --max-time 8 "http://localhost:9090/api/v1/targets" 2>/dev/null \
            | grep -o '"health":"up"' | grep -c . || true)"
    # localhost:9090 (prometheus self-scrape) is one of the "up" targets; require the
    # aztec-node targets to be up too, i.e. more ups than just prometheus itself.
    if [ "$_up" -ge $((_n_total + 1)) ]; then _tgt_ok=1; break; fi
    _i=$((_i+1)); sleep 4
  done
  if [ "$_tgt_ok" -eq 1 ]; then
    c_green "Prometheus targets are up ($_n_total node target(s) reporting)."
  else
    c_yellow "Not all node targets are up yet ($_up of $((_n_total + 1)) up, incl. prometheus). Check each node is reachable and firewall-open on :8889 (open http://localhost:9090/targets to inspect)."
  fi
  if [ "$_am_ok" -eq 1 ]; then
    report_alert_delivery "$_dir/alertmanager.yml" || true
  else
    c_red "Could not restart Alertmanager, so it may still use the old settings. Check 'docker logs aztec-alertmanager', then run option 2 again."
  fi
}

# ---- status / uninstall ----
show_status() {
  state_load
  header "Status"
  info "OS: $OS"
  info "State file: $STATE_FILE"
  [ -f "$STATE_FILE" ] && sed 's/^/  /' "$STATE_FILE"
  _nodes="$(nodes_load_string)"
  if [ -n "$_nodes" ]; then
    info "Monitored nodes:"
    node_list_print "$_nodes"
  fi
  if have_cmd docker && docker info >/dev/null 2>&1; then
    info "Containers:"
    docker ps --format '  {{.Names}}  {{.Status}}' | grep -E 'aztec-(grafana|prometheus|alertmanager|otel)' || info "  (none running)"
    if curl -fsS --max-time 5 http://localhost:9090/api/v1/targets >/dev/null 2>&1; then
      info "Prometheus target health:"
      curl -fsS http://localhost:9090/api/v1/targets 2>/dev/null | grep -o '"health":"[a-z]*"' | sort | uniq -c | sed 's/^/  /' || info "  (no targets reporting yet)"
    fi
  fi
  info "Telegram configured: ${TELEGRAM_CONFIGURED:-no}"
}

uninstall() {
  state_load
  local _u _d _yn
  printf 'Uninstall which? [1] node-side override  [2] monitoring stack  [c] cancel: '; read -r _u
  case "$_u" in
    1)
      if [ -n "${NODE_COMPOSE:-}" ]; then
        _d="$(dirname "$NODE_COMPOSE")"
        rm -f "$_d/docker-compose.override.yml" "$_d/otel-collector.yaml"
        # --remove-orphans drops the otel-collector service that is no longer in the
        # (now override-less) config; plain 'up -d' would leave it running.
        ( cd "$_d" && docker compose up -d --remove-orphans ) || c_yellow "Removed override, but 'docker compose up -d' reported an issue."
        # Belt-and-suspenders: remove the collector container directly in case it was not
        # tracked as a project orphan.
        docker rm -f aztec-otel-collector >/dev/null 2>&1 || true
        c_green "Removed node override + collector; your base compose was untouched."
        state_unset NODE_COMPOSE; state_unset NODE_INSTANCE
        state_prune_if_empty
      else
        c_yellow "No node install recorded in state."
      fi ;;
    2)
      if [ -n "${MON_DIR:-}" ] && [ -d "$MON_DIR" ]; then
        ( cd "$MON_DIR" && docker compose down ) || c_yellow "'docker compose down' reported an issue."
        printf 'Also delete %s? [y/N]: ' "$MON_DIR"; read -r _yn
        case "$_yn" in y|Y) rm -rf "$MON_DIR"; c_green "Deleted $MON_DIR." ;; *) c_green "Stack stopped; files kept." ;; esac
        state_unset MON_DIR; state_unset MON_NODES; state_unset NODE_ENDPOINT; state_unset MON_INSTANCE_NAME; state_unset TELEGRAM_CONFIGURED
        state_prune_if_empty
      else
        c_yellow "No monitoring install recorded in state."
      fi ;;
    *) info "Cancelled." ;;
  esac
}

# ---- lib-only guard: when sourced as a library, stop here (do not run main) ----
if [ "${AZTEC_MON_LIB_ONLY:-0}" = "1" ]; then
  return 0 2>/dev/null || true
fi

set -euo pipefail

main() {
  state_load
  while :; do
    printf '\n'
    printf '%s\n' "${_C_BOLD}${_C_CYAN}Aztec Monitoring Setup${_C_RESET}"
    printf '%s\n' "${_C_DIM}──────────────────────${_C_RESET}"
    printf '  %s1%s  Set up node metrics        %srun on your Aztec node (Linux)%s\n' "${_C_BOLD}" "${_C_RESET}" "${_C_DIM}" "${_C_RESET}"
    printf '  %s2%s  Set up monitoring stack    %srun on your monitoring machine%s\n' "${_C_BOLD}" "${_C_RESET}" "${_C_DIM}" "${_C_RESET}"
    printf '  %s3%s  Configure / test Telegram  %spush alerts to your phone%s\n' "${_C_BOLD}" "${_C_RESET}" "${_C_DIM}" "${_C_RESET}"
    printf '  %s4%s  Show status                %swhat is installed / running%s\n' "${_C_BOLD}" "${_C_RESET}" "${_C_DIM}" "${_C_RESET}"
    printf '  %s5%s  Uninstall%s\n' "${_C_BOLD}" "${_C_RESET}" ""
    printf '  %s6%s  Exit%s\n' "${_C_BOLD}" "${_C_RESET}" ""
    printf 'Choose: '
    read -r _c || exit 0
    case "$_c" in
      1) setup_node || true ;;
      2) setup_monitoring || true ;;
      3)
        state_load
        _amp="${MON_DIR:-$MON_DIR_DEFAULT}/alertmanager.yml"
        if [ -f "$_amp" ]; then
          # With saved credentials, "test" comes first — no re-pasting the token.
          _t3_tok="$(am_read_token "$_amp")"; _t3_cid="$(am_read_chat_id "$_amp")"
          _t3_reconf=1
          if [ -n "$_t3_tok" ] && [ "$_t3_tok" != "REPLACE_WITH_YOUR_BOT_TOKEN" ] && [ -n "$_t3_cid" ]; then
            if am_check_running "$_amp"; then
              info "Sending a test message with the saved Telegram settings..."
              if tg_send_test "$_t3_tok" "$_t3_cid"; then
                c_green "Test message sent to Telegram."
              else
                c_yellow "Could not send with the saved settings. Check this machine can reach api.telegram.org, or reconfigure below."
              fi
            else
              c_yellow "Skipped the Telegram test: no alert can reach Telegram until Alertmanager runs."
            fi
            printf 'Reconfigure Telegram credentials? [y/N]: '; read -r _yn
            case "$_yn" in y|Y) : ;; *) _t3_reconf=0 ;; esac
          fi
          if [ "$_t3_reconf" -eq 1 ]; then
            if configure_telegram "$_amp"; then
              ( cd "$(dirname "$_amp")" && docker compose up -d --force-recreate alertmanager >/dev/null 2>&1 ) || true
              TELEGRAM_CONFIGURED=yes report_alert_delivery "$_amp" || true
            fi
          fi
        else
          c_yellow "Set up the monitoring stack (option 2) first."
        fi || true ;;
      4) show_status || true ;;
      5) uninstall || true ;;
      6|q|Q) exit 0 ;;
      *) c_yellow "Pick 1-6." ;;
    esac
  done
}
main "$@"
