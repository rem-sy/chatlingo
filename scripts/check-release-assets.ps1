param(
  [Parameter(Mandatory)][string]$Directory,
  [Parameter(Mandatory)][ValidatePattern('^v\d+\.\d+\.\d+$')][string]$Tag,
  [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string]$Commit,
  [switch]$WriteReceipt
)

$ErrorActionPreference = 'Stop'
$version = $Tag.Substring(1)
$setup = "ChatLingo_${version}_x64-setup.exe"
$names = @($setup, "$setup.sig", 'chatlingo.exe', 'latest.json')
$receiptName = 'verified-files.json'
$receiptPath = Join-Path $Directory $receiptName
$expectedNames = if ($WriteReceipt) { $names } else { $names + $receiptName }
$entries = @(Get-ChildItem -LiteralPath $Directory -Force)
if ($entries.Count -ne $expectedNames.Count -or ($entries | Where-Object { $_.PSIsContainer -or $_.Name -cnotin $expectedNames })) {
  throw 'Unexpected candidate directory contents.'
}

$manifest = Get-Content -LiteralPath (Join-Path $Directory 'latest.json') -Raw | ConvertFrom-Json
$signature = (Get-Content -LiteralPath (Join-Path $Directory "$setup.sig") -Raw).Trim()
$platform = $manifest.platforms.'windows-x86_64'
$installerUrl = "https://github.com/rem-sy/chatlingo/releases/download/$Tag/$setup"
if ($manifest.version -ne $version -or $platform.url -cne $installerUrl -or !$signature -or $platform.signature -cne $signature) {
  throw 'The updater manifest must match the candidate version, installer URL and signature.'
}

$files = foreach ($name in $names) {
  $item = Get-Item -LiteralPath (Join-Path $Directory $name)
  [ordered]@{
    name = $item.Name
    size = $item.Length
    digest = 'sha256:' + (Get-FileHash -LiteralPath $item.FullName).Hash.ToLowerInvariant()
  }
}

if ($WriteReceipt) {
  [ordered]@{ tag = $Tag; commit = $Commit; files = @($files) } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $receiptPath -Encoding utf8
  exit 0
}

$receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
if ($receipt.tag -cne $Tag -or $receipt.commit -cne $Commit -or $receipt.files.Count -ne $names.Count) {
  throw 'The verification receipt must belong to the requested tag and commit.'
}
foreach ($file in $files) {
  $recorded = @($receipt.files | Where-Object { $_.name -ceq $file.name })
  if ($recorded.Count -ne 1 -or $recorded[0].size -ne $file.size -or $recorded[0].digest -cne $file.digest) {
    throw "Candidate verification failed for $($file.name)."
  }
}
Write-Output "Verified all four candidate assets for $Tag at $Commit."
