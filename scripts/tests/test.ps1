. "$PSScriptRoot/../aws-auth.ps1"

$script:failures = 0
function check([string]$Name, [string]$Expected, [string]$Actual) {
    if ($Expected -ceq $Actual) {
        "ok - $Name"
    } else {
        "not ok - ${Name}: expected [$Expected] got [$Actual]"
        $script:failures++
    }
}

function iso_in([int]$Seconds) {
    [DateTimeOffset]::UtcNow.AddSeconds($Seconds).ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [cultureinfo]::InvariantCulture)
}

function color([int]$Code) {
    "$([char]27)[${Code}m"
}

function aws-auth {
    $arguments = $args
    $all = $arguments -join ' '
    $global:StubArgs = $all
    $global:LASTEXITCODE = 0
    $noToken = $arguments.Count -ge 3 -and $arguments[2] -eq 'notoken'
    switch -Wildcard ($all) {
        'alias list --select' { 'picked'; return }
        'eks context list --select' { 'picked-ctx'; return }
        'eval --alias broken*' { $global:LASTEXITCODE = 1; return }
        'eks context path broken*' { $global:LASTEXITCODE = 1; return }
        'eval *' {
            '$env:AWS_ACCESS_KEY_ID="id"'
            '$env:AWS_SECRET_ACCESS_KEY="secret"'
            if (-not $noToken) { '$env:AWS_SESSION_TOKEN="token"' }
            '$env:AWS_REGION="eu-west-2"'
            '$env:AWS_DEFAULT_REGION="eu-west-2"'
            '$env:AWS_AUTH_SESSION_EXPIRATION="2099-01-01T00:00:00Z"'
            return
        }
        'eks context path *' {
            if ($arguments.Count -ge 6) { "/kube/$($arguments[3])-$($arguments[5])" } else { "/kube/$($arguments[3])" }
            return
        }
    }
}

function kubectl { 'saved-ns' }

awsauth np
check 'awsauth sets the key' 'id' $env:AWS_ACCESS_KEY_ID
check 'awsauth sets the secret' 'secret' $env:AWS_SECRET_ACCESS_KEY
check 'awsauth sets the token' 'token' $env:AWS_SESSION_TOKEN
check 'awsauth sets the region' 'eu-west-2' $env:AWS_REGION
check 'awsauth sets the default region' 'eu-west-2' $env:AWS_DEFAULT_REGION
check 'awsauth sets the expiration' '2099-01-01T00:00:00Z' $env:AWS_AUTH_SESSION_EXPIRATION
check 'awsauth sets the alias' 'np' $env:AWS_AUTH_ALIAS
check 'awsauth passes the alias' 'eval --alias np --shell powershell' $global:StubArgs

awsauth -t np
check 'awsauth -t refreshes' 'eval --alias np --shell powershell --refresh-sts-token' $global:StubArgs

awsauth notoken
check 'an alias without a token drops the old one' 'False' (Test-Path Env:AWS_SESSION_TOKEN)
check 'the fields after a missing token line up' 'eu-west-2' $env:AWS_REGION
check 'an alias without a token keeps the expiration' '2099-01-01T00:00:00Z' $env:AWS_AUTH_SESSION_EXPIRATION

awsauth
check 'awsauth without an alias picks one' 'picked' $env:AWS_AUTH_ALIAS

awsauth broken
check 'a failed awsauth keeps the alias' 'picked' $env:AWS_AUTH_ALIAS

awsauth_clean
foreach ($name in 'AWS_ACCESS_KEY_ID', 'AWS_SECRET_ACCESS_KEY', 'AWS_SESSION_TOKEN', 'AWS_REGION',
    'AWS_DEFAULT_REGION', 'AWS_AUTH_SESSION_EXPIRATION', 'AWS_AUTH_ALIAS') {
    check "awsauth_clean unsets $name" 'False' (Test-Path "Env:$name")
}

check 'awsauth_status is empty without an alias' '' (awsauth_status)

$env:AWS_AUTH_ALIAS = 'np'
$env:AWS_AUTH_SESSION_EXPIRATION = iso_in 5430
check 'status above an hour' "($(color 32)np 1h30m$(color 0))" (awsauth_status)
$env:AWS_AUTH_SESSION_EXPIRATION = iso_in 3630
check 'status at an hour' "($(color 33)np 1h00m$(color 0))" (awsauth_status)
$env:AWS_AUTH_SESSION_EXPIRATION = iso_in 2730
check 'status above half an hour' "($(color 33)np 45m$(color 0))" (awsauth_status)
$env:AWS_AUTH_SESSION_EXPIRATION = iso_in 630
check 'status below half an hour' "($(color 31)np 10m$(color 0))" (awsauth_status)
$env:AWS_AUTH_SESSION_EXPIRATION = iso_in -300
check 'status once expired' "($(color 31)np expired$(color 0))" (awsauth_status)
Remove-Item Env:AWS_AUTH_SESSION_EXPIRATION
check 'status without an expiration' "($(color 31)np ?$(color 0))" (awsauth_status)
$env:AWS_AUTH_SESSION_EXPIRATION = 'soon'
check 'status with an unreadable expiration' "($(color 31)np ?$(color 0))" (awsauth_status)
awsauth_clean

kctx np kube-system
check 'kctx sets KUBECONFIG' '/kube/np-kube-system' $env:KUBECONFIG
check 'kctx sets the context' 'np' $env:AWS_AUTH_EKS_CONTEXT
check 'kctx sets the namespace' 'kube-system' $env:AWS_AUTH_EKS_NAMESPACE
check 'kctx_status' "[$(color 32)np$(color 0)|$(color 31)kube-system$(color 0)]" (kctx_status)

kctx np
check 'kctx reads the saved namespace' 'saved-ns' $env:AWS_AUTH_EKS_NAMESPACE

kctx
check 'kctx without a context picks one' 'picked-ctx' $env:AWS_AUTH_EKS_CONTEXT

kctx broken
check 'a failed kctx keeps the context' 'picked-ctx' $env:AWS_AUTH_EKS_CONTEXT

kctx_clean
foreach ($name in 'KUBECONFIG', 'AWS_AUTH_EKS_CONTEXT', 'AWS_AUTH_EKS_NAMESPACE') {
    check "kctx_clean unsets $name" 'False' (Test-Path "Env:$name")
}
check 'kctx_status is empty without a context' '' (kctx_status)

if ($script:failures -gt 0) { exit 1 }
