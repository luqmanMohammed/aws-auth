# Switch the shell between aws-auth aliases and saved EKS contexts. Source from config.fish:
#
#   source /path/to/aws-auth/scripts/aws-auth.fish
#
# and show the status from fish_right_prompt:
#
#   function fish_right_prompt
#       awsauth_status
#       kctx_status
#   end

function awsauth --description 'Load the credentials of an aws-auth alias'
    argparse t -- $argv; or return
    set -l name $argv[1]
    set -l refresh
    set -q _flag_t; and set refresh --refresh-sts-token

    if test -z "$name"
        set name (aws-auth alias list --select); or return
    end
    set -l creds (aws-auth eval --alias $name --shell sh $refresh); or return

    set -e AWS_SESSION_TOKEN AWS_AUTH_SESSION_EXPIRATION
    printf '%s\n' $creds | source
    set -gx AWS_AUTH_ALIAS $name
end

function awsauth_clean --description 'Remove aws-auth credentials from the shell'
    set -e AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_REGION \
        AWS_DEFAULT_REGION AWS_AUTH_SESSION_EXPIRATION AWS_AUTH_ALIAS
end

function _awsauth_epoch
    test -n "$argv[1]"; or return 1
    date -u -d $argv[1] +%s 2>/dev/null
    or date -u -j -f '%Y-%m-%dT%H:%M:%SZ' $argv[1] +%s 2>/dev/null
end

function awsauth_status --description 'Print the aws-auth alias and the time its credentials have left'
    test -n "$AWS_AUTH_ALIAS"; or return 0

    set -l expiry (_awsauth_epoch "$AWS_AUTH_SESSION_EXPIRATION")
    if test -z "$expiry"
        printf '(%s%s ?%s)' (set_color red) $AWS_AUTH_ALIAS (set_color normal)
        return 0
    end

    set -l seconds (math $expiry - (date +%s))
    set -l minutes (math "floor($seconds / 60)")
    set -l color red
    set -l text expired
    if test $seconds -gt 0
        if test $minutes -ge 60
            set text (printf '%dh%02dm' (math "floor($minutes / 60)") (math "$minutes % 60"))
        else
            set text {$minutes}m
        end
        if test $minutes -gt 60
            set color green
        else if test $minutes -gt 30
            set color yellow
        end
    end
    printf '(%s%s %s%s)' (set_color $color) $AWS_AUTH_ALIAS $text (set_color normal)
end

function kctx --description 'Point KUBECONFIG at a saved aws-auth EKS context'
    set -l context $argv[1]
    set -l namespace $argv[2]
    set -l namespace_args

    if test -z "$context"
        set context (aws-auth eks context list --select); or return
    end
    test -n "$namespace"; and set namespace_args --namespace $namespace

    set -l kubeconfig (aws-auth eks context path $context $namespace_args); or return

    if test -z "$namespace"
        set namespace (kubectl config view --kubeconfig $kubeconfig --minify -o 'jsonpath={..namespace}' 2>/dev/null)
    end
    test -n "$namespace"; or set namespace default

    set -gx KUBECONFIG $kubeconfig
    set -gx AWS_AUTH_EKS_CONTEXT $context
    set -gx AWS_AUTH_EKS_NAMESPACE $namespace
end

function kctx_clean --description 'Leave the aws-auth EKS context'
    set -e KUBECONFIG AWS_AUTH_EKS_CONTEXT AWS_AUTH_EKS_NAMESPACE
end

function kctx_status --description 'Print the aws-auth EKS context and namespace'
    test -n "$AWS_AUTH_EKS_CONTEXT"; or return 0
    printf '[%s%s%s|%s%s%s]' \
        (set_color green) $AWS_AUTH_EKS_CONTEXT (set_color normal) \
        (set_color red) $AWS_AUTH_EKS_NAMESPACE (set_color normal)
end
