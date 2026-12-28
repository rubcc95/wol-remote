# Send a Wake-on-LAN magic packet on all active IPv4 network interfaces.
$mac = '@MAC@'
$octets = [byte[]]($mac -split ':' | ForEach-Object { [Convert]::ToByte($_, 16) })
$packet = [byte[]](@(255) * 6 + $octets * 16)
$dest = New-Object Net.IPEndPoint ([Net.IPAddress]::Broadcast), 9

$sent = 0
foreach ($nic in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
    if ($nic.OperationalStatus -ne 'Up' -or $nic.NetworkInterfaceType -eq 'Loopback') { continue }
    foreach ($ip in $nic.GetIPProperties().UnicastAddresses) {
        if ($ip.Address.AddressFamily -ne 'InterNetwork') { continue }
        try {
            $udp = New-Object Net.Sockets.UdpClient (New-Object Net.IPEndPoint $ip.Address, 0)
            $udp.EnableBroadcast = $true
            1..3 | ForEach-Object { [void]$udp.Send($packet, $packet.Length, $dest) }
            $udp.Close()
            $sent++
            Write-Host "Sent from $($ip.Address) ($($nic.Name))"
        } catch {
            Write-Host "Failed to send from $($ip.Address): $($_.Exception.Message)"
        }
    }
}
if ($sent) { Write-Host "Magic packet sent to $mac. The PC should boot in a few seconds." }
else { Write-Host 'This computer is not connected to any network.' }
