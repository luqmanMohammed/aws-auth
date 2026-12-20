# Switch the shell between aws-auth aliases and saved EKS contexts, in PowerShell 7 on any
# platform or Windows PowerShell 5.1. Dot-source from $PROFILE:
#
#   . /path/to/aws-auth/scripts/aws-auth.ps1
#
# and show the status from your prompt function, for example:
#
#   function prompt { "$(awsauth_status)$(kctx_status) PS $($executionContext.SessionState.Path.CurrentLocation)> " }

function awsauth {
    param([switch]$t, [string]$Name)

    if (-not $Name) {
        $Name = aws-auth alias list --select
        if ($LASTEXITCODE -ne 0 -or -not $Name) { return }
    }
    $arguments = @('eval', '--alias', $Name, '--shell', 'powershell')
    if ($t) { $arguments += '--refresh-sts-token' }
    $exports = aws-auth @arguments
    if ($LASTEXITCODE -ne 0) { return }

    Remove-Item Env:AWS_SESSION_TOKEN, Env:AWS_AUTH_SESSION_EXPIRATION -ErrorAction SilentlyContinue
    $exports | Out-String | Invoke-Expression
    $env:AWS_AUTH_ALIAS = $Name
}

function awsauth_clean {
    foreach ($name in 'AWS_ACCESS_KEY_ID', 'AWS_SECRET_ACCESS_KEY', 'AWS_SESSION_TOKEN', 'AWS_REGION',
        'AWS_DEFAULT_REGION', 'AWS_AUTH_SESSION_EXPIRATION', 'AWS_AUTH_ALIAS') {
        Remove-Item "Env:$name" -ErrorAction SilentlyContinue
    }
}

function _awsauth_color([int]$Code) {
    "$([char]27)[${Code}m"
}

function awsauth_status {
    if (-not $env:AWS_AUTH_ALIAS) { return }

    $expiry = [DateTimeOffset]::MinValue
    $parsed = [DateTimeOffset]::TryParse(
        $env:AWS_AUTH_SESSION_EXPIRATION,
        [cultureinfo]::InvariantCulture,
        [Globalization.DateTimeStyles]::AssumeUniversal,
        [ref]$expiry)
    if (-not $parsed) {
        return "($(_awsauth_color 31)$($env:AWS_AUTH_ALIAS) ?$(_awsauth_color 0))"
    }

    $seconds = [math]::Floor(($expiry - [DateTimeOffset]::UtcNow).TotalSeconds)
    $minutes = [int][math]::Floor($seconds / 60)
    $color = 31
    $text = 'expired'
    if ($seconds -gt 0) {
        if ($minutes -ge 60) {
            $text = '{0}h{1:00}m' -f [math]::Floor($minutes / 60), ($minutes % 60)
        } else {
            $text = "${minutes}m"
        }
        if ($minutes -gt 60) {
            $color = 32
        } elseif ($minutes -gt 30) {
            $color = 33
        }
    }
    "($(_awsauth_color $color)$($env:AWS_AUTH_ALIAS) $text$(_awsauth_color 0))"
}

function kctx {
    param([string]$Context, [string]$Namespace)

    if (-not $Context) {
        $Context = aws-auth eks context list --select
        if ($LASTEXITCODE -ne 0 -or -not $Context) { return }
    }
    $arguments = @('eks', 'context', 'path', $Context)
    if ($Namespace) { $arguments += @('--namespace', $Namespace) }
    $kubeconfig = aws-auth @arguments
    if ($LASTEXITCODE -ne 0) { return }

    if (-not $Namespace) {
        $Namespace = kubectl config view --kubeconfig $kubeconfig --minify -o 'jsonpath={..namespace}' 2>$null
    }
    if (-not $Namespace) { $Namespace = 'default' }

    $env:KUBECONFIG = $kubeconfig
    $env:AWS_AUTH_EKS_CONTEXT = $Context
    $env:AWS_AUTH_EKS_NAMESPACE = $Namespace
}

function kctx_clean {
    foreach ($name in 'KUBECONFIG', 'AWS_AUTH_EKS_CONTEXT', 'AWS_AUTH_EKS_NAMESPACE') {
        Remove-Item "Env:$name" -ErrorAction SilentlyContinue
    }
}

function kctx_status {
    if (-not $env:AWS_AUTH_EKS_CONTEXT) { return }
    "[$(_awsauth_color 32)$($env:AWS_AUTH_EKS_CONTEXT)$(_awsauth_color 0)|$(_awsauth_color 31)$($env:AWS_AUTH_EKS_NAMESPACE)$(_awsauth_color 0)]"
}
