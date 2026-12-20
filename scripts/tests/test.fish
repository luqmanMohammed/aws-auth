#!/usr/bin/env fish
source (status dirname)/../aws-auth.fish
set -gx TERM xterm-256color

set -g stub_args (mktemp)

set -g failures 0
function check
    if test "$argv[2]" = "$argv[3]"
        echo "ok - $argv[1]"
    else
        echo "not ok - $argv[1]: expected [$argv[2]] got [$argv[3]]"
        set failures (math $failures + 1)
    end
end

function iso_in
    set -l epoch (math (date +%s) + $argv[1])
    date -u -d @$epoch '+%Y-%m-%dT%H:%M:%SZ' 2>/dev/null
    or date -u -r $epoch '+%Y-%m-%dT%H:%M:%SZ'
end

function aws-auth
    echo "$argv" >$stub_args
    switch "$argv"
        case 'alias list --select'
            echo picked
        case 'eks context list --select'
            echo picked-ctx
        case 'eval --alias broken*' 'eks context path broken*'
            echo 'stub failure' >&2
            return 1
        case 'eval *'
            echo "export AWS_ACCESS_KEY_ID='id'"
            echo "export AWS_SECRET_ACCESS_KEY='secret'"
            test "$argv[3]" = notoken; or echo "export AWS_SESSION_TOKEN='token'"
            echo "export AWS_REGION='eu-west-2'"
            echo "export AWS_DEFAULT_REGION='eu-west-2'"
            echo "export AWS_AUTH_SESSION_EXPIRATION='2099-01-01T00:00:00Z'"
        case 'eks context path *'
            if set -q argv[6]
                echo /kube/$argv[4]-$argv[6]
            else
                echo /kube/$argv[4]
            end
    end
end

function kubectl
    echo saved-ns
end

awsauth np
check "awsauth sets the key" id "$AWS_ACCESS_KEY_ID"
check "awsauth sets the secret" secret "$AWS_SECRET_ACCESS_KEY"
check "awsauth sets the token" token "$AWS_SESSION_TOKEN"
check "awsauth sets the region" eu-west-2 "$AWS_REGION"
check "awsauth sets the default region" eu-west-2 "$AWS_DEFAULT_REGION"
check "awsauth sets the expiration" 2099-01-01T00:00:00Z "$AWS_AUTH_SESSION_EXPIRATION"
check "awsauth sets the alias" np "$AWS_AUTH_ALIAS"
check "awsauth passes the alias" "eval --alias np --shell sh" (cat $stub_args)

awsauth -t np
check "awsauth -t refreshes" "eval --alias np --shell sh --refresh-sts-token" (cat $stub_args)

awsauth notoken
set -q AWS_SESSION_TOKEN
check "an alias without a token drops the old one" 1 $status
check "the fields after a missing token line up" eu-west-2 "$AWS_REGION"
check "an alias without a token keeps the expiration" 2099-01-01T00:00:00Z "$AWS_AUTH_SESSION_EXPIRATION"

awsauth
check "awsauth without an alias picks one" picked "$AWS_AUTH_ALIAS"

awsauth broken 2>/dev/null
check "a failed awsauth returns non-zero" 1 $status
check "a failed awsauth keeps the alias" picked "$AWS_AUTH_ALIAS"

awsauth_clean
for var in AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
        AWS_DEFAULT_REGION AWS_AUTH_SESSION_EXPIRATION AWS_AUTH_ALIAS
    set -q $var
    check "awsauth_clean unsets $var" 1 $status
end

check "awsauth_status is empty without an alias" "" (awsauth_status | string collect)

set -l red (set_color red)
set -l yellow (set_color yellow)
set -l green (set_color green)
set -l normal (set_color normal)

set -gx AWS_AUTH_ALIAS np
set -gx AWS_AUTH_SESSION_EXPIRATION (iso_in 5430)
check "status above an hour" "($green""np 1h30m$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION (iso_in 3630)
check "status at an hour" "($yellow""np 1h00m$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION (iso_in 2730)
check "status above half an hour" "($yellow""np 45m$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION (iso_in 630)
check "status below half an hour" "($red""np 10m$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION (iso_in -300)
check "status once expired" "($red""np expired$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION ""
check "status without an expiration" "($red""np ?$normal)" (awsauth_status)
set -gx AWS_AUTH_SESSION_EXPIRATION soon
check "status with an unreadable expiration" "($red""np ?$normal)" (awsauth_status)
awsauth_clean

kctx np kube-system
check "kctx sets KUBECONFIG" /kube/np-kube-system "$KUBECONFIG"
check "kctx sets the context" np "$AWS_AUTH_EKS_CONTEXT"
check "kctx sets the namespace" kube-system "$AWS_AUTH_EKS_NAMESPACE"
check "kctx_status" "[$green""np$normal|$red""kube-system$normal]" (kctx_status)

kctx np
check "kctx reads the saved namespace" saved-ns "$AWS_AUTH_EKS_NAMESPACE"

kctx
check "kctx without a context picks one" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx broken 2>/dev/null
check "a failed kctx returns non-zero" 1 $status
check "a failed kctx keeps the context" picked-ctx "$AWS_AUTH_EKS_CONTEXT"

kctx_clean
for var in KUBECONFIG AWS_AUTH_EKS_CONTEXT AWS_AUTH_EKS_NAMESPACE
    set -q $var
    check "kctx_clean unsets $var" 1 $status
end
check "kctx_status is empty without a context" "" (kctx_status | string collect)

rm -f $stub_args
test $failures -eq 0
