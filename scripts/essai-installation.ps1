<#
.SYNOPSIS
  Éprouve l'archive Windows sur une machine jetable (exécuteur de CI), en administrateur :
    .\scripts\essai-installation.ps1 -Archive <tafarina-agent-X-win-x64.zip> -Serveur <serveur_essai.exe>
.DESCRIPTION
  Contre une Tafarina simulée (agent/examples/serveur_essai.rs) : installation neuve, puis reprise d'un agent
  installé sous l'ancien nom, dont l'identité est chiffrée ici par .NET sous l'ancienne entropie. À lancer dans
  Windows PowerShell 5.1, celui des postes. Refuse une machine qui porte déjà un agent.
#>
param([Parameter(Mandatory)][string]$Archive, [Parameter(Mandatory)][string]$Serveur)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security

$donnees = Join-Path $env:ProgramData 'Tafarina\Agent'
$anciennes = Join-Path $env:ProgramData 'S-Aloha\Agent'
foreach ($dossier in $donnees, $anciennes) { if (Test-Path $dossier) { throw "$dossier existe : cette machine porte déjà un agent." } }

$essai = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
New-Item -ItemType Directory $essai | Out-Null
Expand-Archive $Archive $essai
$installateur = (Get-ChildItem $essai -Recurse -Filter install.ps1).FullName
$requetes = Join-Path $essai 'requetes.jsonl'
$configuration = Join-Path $donnees 'agent.json'
$identite = Join-Path $donnees 'identity.dat'
$debut = Get-Date

function Recu($route) { [bool](Select-String -Path $requetes -SimpleMatch "/api/agent/$route" -Quiet) }
function Evenements { @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'tafarina-agent'; StartTime = $debut } -ErrorAction SilentlyContinue | ForEach-Object Message) }
function Dechiffre($entropie) {
  [Text.Encoding]::UTF8.GetString([Security.Cryptography.ProtectedData]::Unprotect(
    [IO.File]::ReadAllBytes($identite), [Text.Encoding]::UTF8.GetBytes($entropie), 'LocalMachine'))
}
function Verifie($quoi, [scriptblock]$test) {
  for ($i = 0; $i -lt 150; $i++) { if (& $test) { Write-Host "ok : $quoi"; return }; Start-Sleep -Milliseconds 200 }
  Evenements | Write-Host
  Get-Content $requetes | Write-Host
  throw "ÉCHEC : $quoi"
}

$processus = Start-Process $Serveur $essai -PassThru -WindowStyle Hidden
try {
  Verifie "serveur d'essai prêt" { Test-Path (Join-Path $essai 'adresse.txt') }
  # Une chaîne nue : celle de Get-Content porte des propriétés, que ConvertTo-Json écrirait comme un objet.
  $adresse = [IO.File]::ReadAllText((Join-Path $essai 'adresse.txt'))
  $autorite = Join-Path $essai 'ca.pem'

  Write-Host '== Installation neuve'
  & $installateur -Server $adresse -Token sae_essai -CaFile $autorite
  Verifie 'enrôlement reçu' { Recu 'enroll' }
  Verifie 'rapport reçu' { Recu 'report' }
  Verifie "rapport au journal des événements" { (Evenements) -match 'Rapport déposé' }
  Verifie 'service démarré sous LocalService' {
    $service = Get-CimInstance Win32_Service -Filter "Name='TafarinaAgent'"
    $service.State -eq 'Running' -and $service.DelayedAutoStart -and $service.PathName -match '^".+" run$' -and $service.StartName -eq 'NT AUTHORITY\LocalService'
  }
  Verifie 'jeton effacé de la configuration' { (Get-Content -Raw $configuration) -notmatch 'sae_' }
  Verifie "identité chiffrée sous l'entropie d'aujourd'hui, relue par .NET" { (Dechiffre "Tafarina agent d'inventaire") -eq '{"agentId":42,"secret":"saa_essai"}' }
  Verifie 'ni jeton ni secret au journal' { -not ((Evenements) -match 'sae_|saa_') }
  $rapport = (Get-Content -Encoding UTF8 $requetes)[-1] | ConvertFrom-Json
  $corps = $rapport.body
  Verifie 'inventaire rempli' { $rapport.agent -eq 'Agent 42' -and $corps.hostname -and $corps.operatingSystem -and $corps.interfaces -and $corps.software -and $corps.services }
  Write-Host "$($corps.operatingSystem) $($corps.osVersion) | $($corps.kind) | $($corps.manufacturer) | $($corps.model) | série lue : $([bool]$corps.serialNumber) | $($corps.interfaces.Count) interfaces, $($corps.software.Count) logiciels, $($corps.services.Count) services"

  Write-Host "== Reprise d'un agent installé sous l'ancien nom"
  Stop-Service TafarinaAgent
  sc.exe delete TafarinaAgent | Out-Null
  Remove-Item -Recurse -Force $donnees
  New-Item -ItemType Directory $anciennes | Out-Null
  Copy-Item $autorite (Join-Path $anciennes 'ca.pem')
  @{ server = $adresse; caFile = (Join-Path $anciennes 'ca.pem') } | ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $anciennes 'agent.json')
  $ancienne = [Text.Encoding]::UTF8.GetBytes("S-Aloha agent d'inventaire")
  $chiffree = [Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes('{"agentId":42,"secret":"saa_essai"}'), $ancienne, 'LocalMachine')
  [IO.File]::WriteAllBytes((Join-Path $anciennes 'identity.dat'), $chiffree)
  Clear-Content $requetes
  & $installateur
  Verifie 'rapport reçu' { Recu 'report' }
  Verifie 'aucun nouvel enrôlement' { -not (Recu 'enroll') }
  Verifie "identité rechiffrée sous l'entropie d'aujourd'hui" { (Dechiffre "Tafarina agent d'inventaire") -eq '{"agentId":42,"secret":"saa_essai"}' }
  Verifie 'ancienne installation retirée' { -not (Test-Path $anciennes) }
  Verifie 'arrêt propre' { Stop-Service TafarinaAgent; (Get-Service TafarinaAgent).Status -eq 'Stopped' }
  sc.exe delete TafarinaAgent | Out-Null
  Remove-Item -Recurse -Force $donnees, (Join-Path $env:ProgramFiles 'Tafarina\Agent')
  Write-Host 'Installation éprouvée.'
} finally {
  Stop-Process $processus
}
