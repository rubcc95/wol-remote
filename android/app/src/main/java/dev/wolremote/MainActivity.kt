package dev.wolremote

import android.app.Activity
import android.os.Bundle

/**
 * Actividad principal que recibe los deep links `wolremote://vincular?...`
 * (funciona en APKs auto-firmados sin verificación de dominio).
 */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Aquí se montará la superficie gráfica Rune (wgpu) cuando se active la UI.
        // El intent entrante trae: intent?.data (wolremote://vincular?url=...&codigo=...)
    }
}
