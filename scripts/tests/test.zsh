#!/usr/bin/env zsh
source "${0:A:h}/../aws-auth.zsh"
zmodload -F zsh/datetime b:strftime p:EPOCHSECONDS

stub_args="$(mktemp)"
trap 'rm -f "$stub_args"' EXIT

failures=0
check() {
    if [[ "$2" == "$3" ]]; then
        print -r -- "ok - $1"
    else
        print -r -- "not ok - $1: expected [$2] got [$3]"
        (( failures++ ))
    fi
}

iso_in() {
    local TZ=UTC
    strftime '%Y-%m-%dT%H:%M:%SZ' $(( EPOCHSECONDS + $1 ))
}

aws-auth() {
    print -r -- "$*" >| "$stub_args"
    case "$*" in
        "alias list --select") print picked ;;
        "eks context list --select") print picked-ctx ;;
        "eval --alias broken"* | "eks context path broken"*)
            print -u2 "stub failure"
            return 1
            ;;
        "eval "*)
            print "export AWS_ACCESS_KEY_ID='id'"
            print "export AWS_SECRET_ACCESS_KEY='secret'"
            [[ "$3" == notoken ]] || print "export AWS_SESSION_TOKEN='token'"
            print "export AWS_REGION='eu-west-2'"
            print "export AWS_DEFAULT_REGION='eu-west-2'"
            print "export AWS_AUTH_SESSION_EXPIRATION='2099-01-01T00:00:00Z'"
            ;;
        "eks context path "*) print "/kube/$4${6:+-$6}" ;;
    esac
}
kubectl() { print saved-ns; }

awsauth np
check "awsauth sets the key" id "$AWS_ACCESS_KEY_ID"
check "awsauth sets the secret" secret "$AWS_SECRET_ACCESS_KEY"
check "awsauth sets the token" token "$AWS_SESSION_TOKEN"
check "awsauth sets the region" eu-west-2 "$AWS_REGION"
check "awsauth sets the default region" eu-west-2 "$AWS_DEFAULT_REGION"
check "awsauth sets the expiration" 2099-01-01T00:00:00Z "$AWS_AUTH_SESSION_EXPIRATION"
check "awsauth sets the alias" np "$AWS_AUTH_ALIAS"
check "awsauth passes the alias" "eval --alias np --shell sh" "$(<$stub_args)"

awsauth -t np
check "awsauth -t refreshes" "eval --alias np --shell sh --refresh-sts-token" "$(<$stub_args)"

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
    check "awsauth_clean unsets $var" "" "${(P)var+set}"
done

check "awsauth_status is empty without an alias" "" "$(awsauth_status)"

export AWS_AUTH_ALIAS=np
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 5430)"
check "status above an hour" "(%F{green}np 1h30m%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 3630)"
check "status at an hour" "(%F{yellow}np 1h00m%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 2730)"
check "status above half an hour" "(%F{yellow}np 45m%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in 630)"
check "status below half an hour" "(%F{red}np 10m%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="$(iso_in -300)"
check "status once expired" "(%F{red}np expired%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION=""
check "status without an expiration" "(%F{red}np ?%f)" "$(awsauth_status)"
AWS_AUTH_SESSION_EXPIRATION="soon"
check "status with an unreadable expiration" "(%F{red}np ?%f)" "$(awsauth_status)"
awsauth_clean

kctx np kube-system
check "kctx sets KUBECONFIG" /kube/np-kube-system "$KUBECONFIG"
check "kctx sets the context" np "$AWS_AUTH_EKS_CONTEXT"
check "kctx sets the namespace" kube-system "$AWS_AUTH_EKS_NAMESPACE"
check "kctx_status" "[%F{green}np%f|%F{red}kube-system%f]" "$(kctx_status)"

kctx np
check "kctx reads the saved namespace" saved-ns "$AWS_AUTH_EKS_NAMESPACE"

kctx
check "kctx without a context picks one" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx broken 2>/dev/null
check "a failed kctx returns non-zero" 1 "$?"
check "a failed kctx keeps the context" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx_clean
for var in KUBECONFIG AWS_AUTH_EKS_CONTEXT AWS_AUTH_EKS_NAMESPACE; do
    check "kctx_clean unsets $var" "" "${(P)var+set}"
done
check "kctx_status is empty without a context" "" "$(kctx_status)"

(( failures == 0 ))
