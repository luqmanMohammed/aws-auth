# Switch the shell between aws-auth aliases and saved EKS contexts. Source from .zshrc:
#
#   source /path/to/aws-auth/scripts/aws-auth.zsh
#   setopt prompt_subst
#   RPS1='$(awsauth_status)$(kctx_status)'"$RPS1"

awsauth() {
    local -a refresh
    zparseopts -D -E t=refresh || return
    local name="$1" creds

    if [[ -z "$name" ]]; then
        name="$(aws-auth alias list --select)" || return
    fi
    creds="$(aws-auth eval --alias "$name" --shell sh ${refresh:+--refresh-sts-token})" || return

    unset AWS_SESSION_TOKEN AWS_AUTH_SESSION_EXPIRATION
    eval "$creds"
    export AWS_AUTH_ALIAS="$name"
}

awsauth_clean() {
    unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
        AWS_DEFAULT_REGION AWS_AUTH_SESSION_EXPIRATION AWS_AUTH_ALIAS
}

awsauth_status() {
    [[ -z "$AWS_AUTH_ALIAS" ]] && return 0
    zmodload -F zsh/datetime b:strftime p:EPOCHSECONDS

    local TZ=UTC expiry
    if ! strftime -r -s expiry '%Y-%m-%dT%H:%M:%SZ' "$AWS_AUTH_SESSION_EXPIRATION" 2>/dev/null; then
        print -rn -- "(%F{red}${AWS_AUTH_ALIAS} ?%f)"
        return 0
    fi

    local seconds=$(( expiry - EPOCHSECONDS ))
    local minutes=$(( seconds / 60 )) color=red text=expired
    if (( seconds > 0 )); then
        if (( minutes >= 60 )); then
            text="$(printf '%dh%02dm' $(( minutes / 60 )) $(( minutes % 60 )))"
        else
            text="${minutes}m"
        fi
        if (( minutes > 60 )); then
            color=green
        elif (( minutes > 30 )); then
            color=yellow
        fi
    fi
    print -rn -- "(%F{$color}${AWS_AUTH_ALIAS} ${text}%f)"
}

kctx() {
    local context="$1" namespace="$2" kubeconfig
    local -a namespace_args

    if [[ -z "$context" ]]; then
        context="$(aws-auth eks context list --select)" || return
    fi
    [[ -n "$namespace" ]] && namespace_args=(--namespace "$namespace")

    kubeconfig="$(aws-auth eks context path "$context" "${namespace_args[@]}")" || return

    if [[ -z "$namespace" ]]; then
        namespace="$(kubectl config view --kubeconfig "$kubeconfig" --minify -o jsonpath='{..namespace}' 2>/dev/null)"
    fi

    export KUBECONFIG="$kubeconfig"
    export AWS_AUTH_EKS_CONTEXT="$context"
    export AWS_AUTH_EKS_NAMESPACE="${namespace:-default}"
}

kctx_clean() {
    unset KUBECONFIG AWS_AUTH_EKS_CONTEXT AWS_AUTH_EKS_NAMESPACE
}

kctx_status() {
    [[ -z "$AWS_AUTH_EKS_CONTEXT" ]] && return 0
    print -rn -- "[%F{green}${AWS_AUTH_EKS_CONTEXT}%f|%F{red}${AWS_AUTH_EKS_NAMESPACE}%f]"
}
