<#
.SYNOPSIS
  Installe l'agent d'inventaire Tafarina sous Windows x64 (CFG-63).
.DESCRIPTION
  À lancer dans PowerShell en administrateur, depuis le dossier qui contient tafarina-agent.exe :
    .\install.ps1 -Server https://tafarina.exemple.org -Token sae_... [-CaFile C:\chemin\ca.pem]
  Mise à jour d'un agent installé sous l'ancien nom (service SAlohaAgent, ADR-0033) : sans paramètre,
    .\install.ps1
  reprend sa configuration et son identité, puis retire l'ancien service : le poste n'est pas
  réenrôlé et un seul agent tourne.
  Le service « TafarinaAgent » tourne sous LocalService. Sa configuration et son identité
  (chiffrée par DPAPI de la machine) sont dans %ProgramData%\Tafarina\Agent, lisibles des seuls
  administrateurs, de SYSTEM et de LocalService ; le jeton d'enrôlement est effacé de la
  configuration dès l'enrôlement réussi.
  Désinstaller : sc.exe stop TafarinaAgent ; sc.exe delete TafarinaAgent, puis supprimer
  %ProgramFiles%\Tafarina\Agent et %ProgramData%\Tafarina\Agent.
#>
param(
  [string]$Server,
  [string]$Token,
  [string]$CaFile
)
$ErrorActionPreference = 'Stop'

$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'À lancer en administrateur.' }
# Ancienne installation (ADR-0033) : sa configuration et son identité sont reprises.
$oldName = 'SAlohaAgent'
$oldBin = Join-Path $env:ProgramFiles 'S-Aloha\Agent'
$oldData = Join-Path $env:ProgramData 'S-Aloha\Agent'
$newData = Join-Path $env:ProgramData 'Tafarina\Agent'
$takeOver = (-not $Server) -and (-not $Token) -and (Test-Path (Join-Path $oldData 'agent.json')) -and -not (Test-Path (Join-Path $newData 'agent.json'))
if (-not $takeOver) {
  if (-not $Server -or -not $Token) { throw 'Paramètres -Server et -Token requis (aucune ancienne installation à reprendre).' }
  if (-not $Server.StartsWith('https://')) { throw "Adresse HTTPS de Tafarina requise : l'agent refuse http://." }
}
if ($CaFile -and -not (Test-Path $CaFile)) { throw "Autorité introuvable : $CaFile" }

$name = 'TafarinaAgent'
$bin = Join-Path $env:ProgramFiles 'Tafarina\Agent'
$data = Join-Path $env:ProgramData 'Tafarina\Agent'
$exe = Join-Path $bin 'tafarina-agent.exe'

if (Get-Service $name -ErrorAction SilentlyContinue) {
  Stop-Service $name -ErrorAction SilentlyContinue
  sc.exe delete $name | Out-Null
  Start-Sleep -Seconds 2
}

# L'ancien service s'arrête avant toute reprise : jamais deux agents sur le même poste.
if (Get-Service $oldName -ErrorAction SilentlyContinue) {
  Stop-Service $oldName -ErrorAction SilentlyContinue
  sc.exe delete $oldName | Out-Null
  Start-Sleep -Seconds 2
}

New-Item -ItemType Directory -Force -Path $bin, $data | Out-Null
Copy-Item (Join-Path $PSScriptRoot 'tafarina-agent.exe') $exe -Force

# Données : héritage coupé ; Administrateurs et SYSTEM en contrôle total, LocalService en modification.
icacls $data /inheritance:r /grant:r '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-18:(OI)(CI)F' '*S-1-5-19:(OI)(CI)M' | Out-Null

# L'identité suit toujours : le poste garde son agent dans la console. Elle est chiffrée par la
# machine ; l'agent la relit sous l'ancienne entropie, puis la réécrit sous la nouvelle.
$oldIdentity = Join-Path $oldData 'identity.dat'
if ((Test-Path $oldIdentity) -and -not (Test-Path (Join-Path $data 'identity.dat'))) { Copy-Item $oldIdentity (Join-Path $data 'identity.dat') }

if ($takeOver) {
  # Même serveur, même autorité ; le chemin de l'autorité suit le nouveau dossier.
  $previous = Get-Content -Raw (Join-Path $oldData 'agent.json') | ConvertFrom-Json
  $config = [ordered]@{ server = $previous.server }
  if ($previous.enrollmentToken) { $config.enrollmentToken = $previous.enrollmentToken }
  if ($previous.caFile -and (Test-Path $previous.caFile)) {
    $ca = Join-Path $data 'ca.pem'
    Copy-Item $previous.caFile $ca -Force
    $config.caFile = $ca
  }
} else {
  $config = [ordered]@{ server = $Server; enrollmentToken = $Token }
  if ($CaFile) {
    $ca = Join-Path $data 'ca.pem'
    Copy-Item $CaFile $ca -Force
    $config.caFile = $ca
  }
}
$config | ConvertTo-Json | Set-Content -Encoding UTF8 -Path (Join-Path $data 'agent.json')

# Source du journal des événements (Application), créée ici : LocalService ne le peut pas.
if (-not [Diagnostics.EventLog]::SourceExists('tafarina-agent')) { [Diagnostics.EventLog]::CreateEventSource('tafarina-agent', 'Application') }

# New-Service et non « sc.exe create » : PowerShell 5.1 transmet mal les guillemets du chemin à un exécutable.
$account = New-Object Management.Automation.PSCredential 'NT AUTHORITY\LocalService', (New-Object Security.SecureString)
New-Service -Name $name -BinaryPathName "`"$exe`" run" -StartupType Automatic -Credential $account `
  -DisplayName "Agent d'inventaire Tafarina" -Description "Envoie l'inventaire du poste à Tafarina (aucune donnée d'utilisateur)." | Out-Null
sc.exe config $name start= delayed-auto | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Démarrage différé du service refusé (sc.exe : $LASTEXITCODE)." }
sc.exe failure $name reset= 86400 actions= restart/60000/restart/60000/restart/300000 | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Reprise sur échec du service refusée (sc.exe : $LASTEXITCODE)." }
Start-Service $name

# L'ancienne installation est retirée une fois la nouvelle démarrée.
if ((Test-Path $oldBin) -or (Test-Path $oldData)) {
  Remove-Item -Recurse -Force $oldBin, $oldData -ErrorAction SilentlyContinue
  Write-Host "Ancien agent (SAlohaAgent) retiré ; son identité est reprise."
}

Write-Host "Agent d'inventaire installé et démarré. Journal : Observateur d'événements, Application, source tafarina-agent."
