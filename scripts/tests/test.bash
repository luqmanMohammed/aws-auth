#!/usr/bin/env bash
# shellcheck source=../aws-auth.bash
source "$(dirname "${BASH_SOURCE[0]}")/../aws-auth.bash"

stub_args="$(mktemp)"
trap 'rm -f "$stub_args"' EXIT

failures=0
check() {
    if [[ "$2" == "$3" ]]; then
        printf 'ok - %s\n' "$1"
    else
        printf 'not ok - %s: expected [%q] got [%q]\n' "$1" "$2" "$3"
        failures=$(( failures + 1 ))
    fi
}

iso_in() {
    local epoch=$(( $(date +%s) + $1 ))
    date -u -d "@$epoch" '+%Y-%m-%dT%H:%M:%SZ' 2>/dev/null ||
        date -u -r "$epoch" '+%Y-%m-%dT%H:%M:%SZ'
}

color() {
    printf '\001\033[%sm\002' "$1"
}

aws-auth() {
    echo "$*" > "$stub_args"
    case "$*" in
        "alias list --select") echo picked ;;
        "eks context list --select") echo picked-ctx ;;
        "eval --alias broken"* | "eks context path broken"*)
            echo "stub failure" >&2
            return 1
            ;;
        "eval "*)
            echo "export AWS_ACCESS_KEY_ID='id'"
            echo "export AWS_SECRET_ACCESS_KEY='secret'"
            [[ "$3" == notoken ]] || echo "export AWS_SESSION_TOKEN='token'"
            echo "export AWS_REGION='eu-west-2'"
            echo "export AWS_DEFAULT_REGION='eu-west-2'"
            echo "export AWS_AUTH_SESSION_EXPIRATION='2099-01-01T00:00:00Z'"
            ;;
        "eks context path "*) echo "/kube/$4${6:+-$6}" ;;
    esac
}
kubectl() { echo saved-ns; }

awsauth np
check "awsauth sets the key" id "$AWS_ACCESS_KEY_ID"
check "awsauth sets the secret" secret "$AWS_SECRET_ACCESS_KEY"
check "awsauth sets the token" token "$AWS_SESSION_TOKEN"
check "awsauth sets the region" eu-west-2 "$AWS_REGION"
check "awsauth sets the default region" eu-west-2 "$AWS_DEFAULT_REGION"
check "awsauth sets the expiration" 2099-01-01T00:00:00Z "$AWS_AUTH_SESSION_EXPIRATION"
check "awsauth sets the alias" np "$AWS_AUTH_ALIAS"
check "awsauth passes the alias" "eval --alias np --shell sh" "$(<"$stub_args")"

awsauth -t np
check "awsauth -t refreshes" "eval --alias np --shell sh --refresh-sts-token" "$(<"$stub_args")"

awsauth notoken
check "an alias without a token drops the old one" "" "${AWS_SESSION_TOKEN+set}"
check "the fields after a missing token line up" eu-west-2 "$AWS_REGION"
check "an alias without a token keeps the expiration" 2099-01-01T00:00:00Z "$AWS_AUTH_SESSION_EXPIRATION"

awsauth
check "awsauth without an alias picks one" picked "$AWS_AUTH_ALIAS"

awsauth broken 2>/dev/null
check "a failed awsauth returns non-zero" 1 "$?"
check "a failed awsauth keeps the alias" picked "$AWS_AUTH_ALIAS"

awsauth_clean
for var in AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
    AWS_DEFAULT_REGION AWS_AUTH_SESSION_EXPIRATION AWS_AUTH_ALIAS; do
    check "awsauth_clean unsets $var" "" "${!var+set}"
done

check "awsauth_status is empty without an alias" "" "$(awsauth_status)"

export AWS_AUTH_ALIAS=np
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 5430)"
check "status above an hour" "($(color 32)np 1h30m$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 3630)"
check "status at an hour" "($(color 33)np 1h00m$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 2730)"
check "status above half an hour" "($(color 33)np 45m$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 630)"
check "status below half an hour" "($(color 31)np 10m$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in -300)"
check "status once expired" "($(color 31)np expired$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION=""
check "status without an expiration" "($(color 31)np ?$(color 0))" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="soon"
check "status with an unreadable expiration" "($(color 31)np ?$(color 0))" "$(awsauth_status)"
awsauth_clean

kctx np kube-system
check "kctx sets KUBECONFIG" /kube/np-kube-system "$KUBECONFIG"
check "kctx sets the context" np "$AWS_AUTH_EKS_CONTEXT"
check "kctx sets the namespace" kube-system "$AWS_AUTH_EKS_NAMESPACE"
check "kctx_status" "[$(color 32)np$(color 0)|$(color 31)kube-system$(color 0)]" "$(kctx_status)"

kctx np
check "kctx reads the saved namespace" saved-ns "$AWS_AUTH_EKS_NAMESPACE"

kctx
check "kctx without a context picks one" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx broken 2>/dev/null
check "a failed kctx returns non-zero" 1 "$?"
check "a failed kctx keeps the context" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx_clean
for var in KUBECONFIG AWS_AUTH_EKS_CONTEXT AWS_AUTH_EKS_NAMESPACE; do
    check "kctx_clean unsets $var" "" "${!var+set}"
done
check "kctx_status is empty without a context" "" "$(kctx_status)"

(( failures == 0 ))
