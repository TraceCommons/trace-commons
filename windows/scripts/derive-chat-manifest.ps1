#Requires -Version 5.1
<#
.SYNOPSIS
  Derives the NEAR AI Chat package manifest from the Gateway's.

.DESCRIPTION
  The release packs one build output twice: once with the Gateway's
  windows/packaging/Package.appxmanifest, once with the manifest this script
  writes. Chat is its own package, so it gets its own identity name and
  display names, and it drops what only the Gateway owns: the tracecommons
  invite protocol, the run-at-login StartupTask, and the ManagedSessionHelper
  application with its execution alias.

  Identity Version and Publisher are left as they are; stamp-package-identity.ps1
  rewrites both afterwards. Application Id "App" is kept: it must equal
  UpdateRelaunch.ApplicationId, which the AUMID relaunch depends on. The
  logo paths are the Gateway's; no Windows-ready Chat asset set exists yet.
  runFullTrust, packageManagement, unvirtualizedResources and both desktop6
  virtualization switches are kept.

  Edits are made on the parsed document, never as text replacement, and every
  expected node is checked before anything is written.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$GatewayManifest,
    [Parameter(Mandatory = $true)][string]$OutPath
)

$ErrorActionPreference = 'Stop'

$chatName = 'Iqlusion.NearAIChat'
$chatDisplayName = 'NEAR AI Chat'
# The Chat cask's description, so the tile adds no new wording.
$chatDescription = 'Private chat with NEAR AI models'

$xml = New-Object System.Xml.XmlDocument
$xml.PreserveWhitespace = $true
$xml.Load((Resolve-Path $GatewayManifest).Path)

$ns = New-Object System.Xml.XmlNamespaceManager($xml.NameTable)
$ns.AddNamespace('f', 'http://schemas.microsoft.com/appx/manifest/foundation/windows10')
$ns.AddNamespace('uap', 'http://schemas.microsoft.com/appx/manifest/uap/windows10')
$ns.AddNamespace('desktop', 'http://schemas.microsoft.com/appx/manifest/desktop/windows10')

function Select-One([string]$XPath) {
    $nodes = @($xml.SelectNodes($XPath, $ns))
    if ($nodes.Count -ne 1) {
        throw "Expected exactly one node for '$XPath' in $GatewayManifest; found $($nodes.Count)."
    }
    return $nodes[0]
}

function Remove-Node($Node) {
    # Take the whitespace text node before it too, so no blank line is left.
    $previous = $Node.PreviousSibling
    $Node.ParentNode.RemoveChild($Node) | Out-Null
    if ($null -ne $previous -and $previous.NodeType -eq [System.Xml.XmlNodeType]::Whitespace) {
        $previous.ParentNode.RemoveChild($previous) | Out-Null
    }
}

(Select-One '/f:Package/f:Identity').SetAttribute('Name', $chatName)
(Select-One '/f:Package/f:Properties/f:DisplayName').InnerText = $chatDisplayName

$app = Select-One '/f:Package/f:Applications/f:Application[@Id="App"]'
$visual = $app.SelectSingleNode('uap:VisualElements', $ns)
$visual.SetAttribute('DisplayName', $chatDisplayName)
$visual.SetAttribute('Description', $chatDescription)

# The protocol and startup extensions are the Gateway's alone.
Remove-Node (Select-One '/f:Package/f:Applications/f:Application[@Id="App"]/f:Extensions/uap:Extension[@Category="windows.protocol"]')
Remove-Node (Select-One '/f:Package/f:Applications/f:Application[@Id="App"]/f:Extensions/desktop:Extension[@Category="windows.startupTask"]')

# An empty Extensions element is not valid in a manifest.
$extensions = Select-One '/f:Package/f:Applications/f:Application[@Id="App"]/f:Extensions'
if (@($extensions.ChildNodes | Where-Object { $_.NodeType -eq [System.Xml.XmlNodeType]::Element }).Count -eq 0) {
    Remove-Node $extensions
}

$helper = Select-One '/f:Package/f:Applications/f:Application[@Id="ManagedSessionHelper"]'
# The comment explaining the helper sits just before it; drop it too.
$before = $helper.PreviousSibling
while ($null -ne $before -and $before.NodeType -eq [System.Xml.XmlNodeType]::Whitespace) {
    $before = $before.PreviousSibling
}
Remove-Node $helper
if ($null -ne $before -and $before.NodeType -eq [System.Xml.XmlNodeType]::Comment) {
    Remove-Node $before
}

$xml.Save([System.IO.Path]::GetFullPath($OutPath))
