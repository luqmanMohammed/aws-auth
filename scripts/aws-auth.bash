# Switch the shell between aws-auth aliases and saved EKS contexts. Source from .bashrc:
#
#   source /path/to/aws-auth/scripts/aws-auth.bash
#   PS1='$(awsauth_status)$(kctx_status) '"$PS1"

awsauth() {
    local refresh=() name creds
    if [[ "$1" == "-t" ]]; then
        refresh=(--refresh-sts-token)
        shift
    fi
    name="$1"

    if [[ -z "$name" ]]; then
        name="$(aws-auth alias list --select)" || return
    fi
    creds="$(aws-auth eval --alias "$name" --shell sh ${refresh[@]+"${refresh[@]}"})" || return

    unset AWS_SESSION_TOKEN AWS_AUTH_SESSION_EXPIRATION
    eval "$creds"
    export AWS_AUTH_ALIAS="$name"
}

awsauth_clean() {
    unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
        AWS_DEFAULT_REGION AWS_AUTH_SESSION_EXPIRATION AWS_AUTH_ALIAS
}

# GNU date first, then BSD date. An empty value would make GNU date print today's midnight.
_awsauth_epoch() {
    [[ -n "$1" ]] || return 1
    date -u -d "$1" +%s 2>/dev/null ||
        date -u -j -f '%Y-%m-%dT%H:%M:%SZ' "$1" +%s 2>/dev/null
}

# \001 and \002 tell readline the escape takes no columns; \[ \] are not read from $(...).
_awsauth_color() {
    printf '\001\033[%sm\002' "$1"
}

awsauth_status() {
    [[ -z "$AWS_AUTH_ALIAS" ]] && return 0

    local expiry
    if ! expiry="$(_awsauth_epoch "$AWS_AUTH_SESSION_EXPIRATION")"; then
        printf '(%s%s ?%s)' "$(_awsauth_color 31)" "$AWS_AUTH_ALIAS" "$(_awsauth_color 0)"
        return 0
    fi

    local seconds=$(( expiry - ${EPOCHSECONDS:-$(date +%s)} ))
    local minutes=$(( seconds / 60 )) color=31 text=expired
    if (( seconds > 0 )); then
        if (( minutes >= 60 )); then
            text="$(printf '%dh%02dm' $(( minutes / 60 )) $(( minutes % 60 )))"
        else
            text="${minutes}m"
        fi
        if (( minutes > 60 )); then
            color=32
        elif (( minutes > 30 )); then
            color=33
        fi
    fi
    printf '(%s%s %s%s)' "$(_awsauth_color "$color")" "$AWS_AUTH_ALIAS" "$text" "$(_awsauth_color 0)"
}

kctx() {
    local context="$1" namespace="$2" kubeconfig
    local namespace_args=()

    if [[ -z "$context" ]]; then
        context="$(aws-auth eks context list --select)" || return
    fi
    [[ -n "$namespace" ]] && namespace_args=(--namespace "$namespace")

    kubeconfig="$(aws-auth eks context path "$context" ${namespace_args[@]+"${namespace_args[@]}"})" || return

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
    printf '[%s%s%s|%s%s%s]' \
        "$(_awsauth_color 32)" "$AWS_AUTH_EKS_CONTEXT" "$(_awsauth_color 0)" \
        "$(_awsauth_color 31)" "$AWS_AUTH_EKS_NAMESPACE" "$(_awsauth_color 0)"
}
