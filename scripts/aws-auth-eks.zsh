# Switch the shell between saved aws-auth EKS contexts. Source from .zshrc:
#
#   source /path/to/aws-auth/scripts/aws-auth-eks.zsh
#   setopt prompt_subst
#   RPS1='$(kctx_status)'"$RPS1"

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
