# Envía la orden de encendido (Wake on LAN) por todas las redes de este ordenador.
$mac = '@MAC@'
$octetos = [byte[]]($mac -split ':' | ForEach-Object { [Convert]::ToByte($_, 16) })
$paquete = [byte[]](@(255) * 6 + $octetos * 16)
$destino = New-Object Net.IPEndPoint ([Net.IPAddress]::Broadcast), 9

$enviados = 0
foreach ($red in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
    if ($red.OperationalStatus -ne 'Up' -or $red.NetworkInterfaceType -eq 'Loopback') { continue }
    foreach ($ip in $red.GetIPProperties().UnicastAddresses) {
        if ($ip.Address.AddressFamily -ne 'InterNetwork') { continue }
        try {
            $udp = New-Object Net.Sockets.UdpClient (New-Object Net.IPEndPoint $ip.Address, 0)
            $udp.EnableBroadcast = $true
            1..3 | ForEach-Object { [void]$udp.Send($paquete, $paquete.Length, $destino) }
            $udp.Close()
            $enviados++
            Write-Host "Enviado desde $($ip.Address) ($($red.Name))"
        } catch {
            Write-Host "No se pudo enviar desde $($ip.Address): $($_.Exception.Message)"
        }
    }
}
if ($enviados) { Write-Host "Orden enviada a $mac. El PC debería arrancar en unos segundos." }
else { Write-Host 'Este ordenador no está conectado a ninguna red.' }
