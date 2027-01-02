// The pairing screen: scan the Mac's QR code with the camera (the only way
// in: the code is a secret, never copied or typed), then compare the
// six-digit code with the Mac's and wait for Pair there. Android keeps the
// whole screen out of screenshots, recordings and mirrored displays.

package com.childishforces.oxide.companion.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.view.WindowManager
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialShapes
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.childishforces.oxide.companion.R
import com.childishforces.oxide.companion.model.PairingModel
import com.childishforces.oxide.companion.support.Device
import kotlinx.coroutines.delay

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun PairingScreen(model: PairingModel, /** Null when it's all the app shows. */ back: (() -> Unit)?) {
    Secure()
    Scaffold(
        topBar = {
            if (back != null) ScreenBar("Pair with OxIDE", back)
            else CenterAlignedTopAppBar(
                { Text("Pair with OxIDE", style = Oxide.heading) },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = Oxide.colors.background))
        },
        containerColor = Oxide.colors.background,
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding), Alignment.Center) {
            Box(Modifier.widthIn(max = 600.dp).fillMaxSize().padding(20.dp), Alignment.Center) {
                when (val step = model.step) {
                    PairingModel.Step.Scanning -> Scanning(model)
                    PairingModel.Step.Connecting -> Steps(Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
                        Spinner(96.dp)
                        Words("Connecting to your Mac…")
                        TextButton(model::cancel) { Text("Cancel") }
                    }
                    is PairingModel.Step.Code -> Compare(step, model)
                    is PairingModel.Step.Failed -> Steps(Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
                        ShapedSign(MaterialShapes.Cookie4Sided, 120.dp, Oxide.colors.scheme.errorContainer) {
                            Sign(R.drawable.sym_warning, 48.dp, tint = Oxide.colors.scheme.onErrorContainer)
                        }
                        Text("Not paired", style = Oxide.display)
                        Words(step.why)
                        // Scanning waits for a tap: the code that failed is
                        // likely still in front of the camera.
                        CardButton("Scan Again", primary = true, onClick = model::again)
                    }
                    PairingModel.Step.Done -> Steps(Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
                        // It turns into place.
                        val turn = remember { Animatable(-90f) }
                        val spring = MaterialTheme.motionScheme.slowSpatialSpec<Float>()
                        LaunchedEffect(Unit) { turn.animateTo(0f, spring) }
                        Box(contentAlignment = Alignment.Center) {
                            ShapedSign(
                                MaterialShapes.Cookie9Sided, 160.dp, Oxide.colors.accent,
                                Modifier.rotate(turn.value)) {}
                            Sign(R.drawable.sym_check, 72.dp, tint = Oxide.colors.scheme.onPrimary)
                        }
                        Text("Paired", style = Oxide.display)
                        LaunchedEffect(Unit) {
                            delay(1000)
                            back?.invoke()
                        }
                    }
                }
            }
        }
    }
}

/** While it's shown, the window is kept out of screenshots and recordings. */
@Composable
private fun Secure() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }
}

@Composable
private fun Steps(arrangement: Arrangement.Vertical, content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).semantics { liveRegion = LiveRegionMode.Polite },
        arrangement, Alignment.CenterHorizontally,
    ) { content() }
}

@Composable
private fun Words(text: String) = Text(text, color = Oxide.colors.textSecondary, textAlign = TextAlign.Center)

@Composable
private fun Compare(step: PairingModel.Step.Code, model: PairingModel) {
    Steps(Arrangement.spacedBy(20.dp, Alignment.CenterVertically)) {
        Text("Compare this code with the one on ${step.mac}", style = Oxide.title, textAlign = TextAlign.Center)
        Text(
            step.code,
            Modifier.background(Oxide.colors.scheme.primaryContainer, RoundedCornerShape(36.dp))
                .padding(horizontal = 28.dp, vertical = 24.dp)
                .semantics { contentDescription = step.code.filter { it.isDigit() }.toList().joinToString(" ") },
            style = Oxide.mono(44f).copy(fontWeight = FontWeight.Bold),
            color = Oxide.colors.scheme.onPrimaryContainer, maxLines = 1)
        Words("If they match, click Pair on your Mac. If they don't, click Don't Pair there: someone else may be trying to pair.")
        Spinner(48.dp)
        TextButton(model::cancel) { Text("Cancel") }
    }
}

@Composable
private fun Scanning(model: PairingModel) {
    Column(Modifier.fillMaxSize(), Arrangement.spacedBy(20.dp), Alignment.CenterHorizontally) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Scan the code on your Mac", style = Oxide.title, textAlign = TextAlign.Center)
            Words("In OxIDE, open Settings ▸ Tools ▸ Mobile Devices and click Pair a Device.")
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().clip(RoundedCornerShape(48.dp)).background(Oxide.colors.card),
            Alignment.Center,
        ) { CameraArea(model::begin) }
    }
}

/**
 * The camera's picture with a frame to aim by. Asks for the camera when
 * needed; without it, says how to allow it: nothing else pairs.
 */
@Composable
private fun CameraArea(found: (String) -> Unit) {
    val context = LocalContext.current
    val allowed = { context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED }
    var granted by remember { mutableStateOf(allowed()) }
    var asked by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(RequestPermission()) {
        granted = it
        asked = true
    }
    // Allowed in Settings meanwhile.
    LifecycleResumeEffect(Unit) {
        granted = allowed()
        onPauseOrDispose {}
    }
    val hasCamera = remember { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    when {
        !hasCamera -> CameraNote(
            "No Camera", "Pairing needs a camera to scan the code on your Mac, and this ${Device.name} has none.")
        granted -> {
            QrScanner(found, Modifier.fillMaxSize().semantics {
                contentDescription = "Camera: point it at the code on your Mac"
            })
            Viewfinder()
        }
        !asked -> {
            CameraNote("Allow the Camera", "It scans the code on your Mac.")
            LaunchedEffect(Unit) { ask.launch(Manifest.permission.CAMERA) }
        }
        else -> CameraNote(
            "The Camera Is Off", "Pairing needs it to scan the code on your Mac. Allow it in Settings.") {
            Button({
                context.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
            }) { Text("Open Settings") }
        }
    }
}

@Composable
private fun CameraNote(title: String, text: String, more: @Composable () -> Unit = {}) {
    Column(Modifier.padding(24.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
        Box(Modifier.padding(bottom = 4.dp)) { Viewfinder(Modifier.size(56.dp), Oxide.colors.textSecondary, 1f) }
        Text(title, style = Oxide.bodyBold)
        Words(text)
        more()
    }
}

/** Four corners in the middle of the camera's picture, to aim by. */
@Composable
private fun Viewfinder(
    modifier: Modifier = Modifier.fillMaxSize(), color: Color = Color.White, part: Float = 0.7f,
) {
    Canvas(modifier) {
        val side = minOf(size.width, size.height) * part
        val at = Offset((size.width - side) / 2, (size.height - side) / 2)
        val arm = side * if (part == 1f) 0.3f else 0.16f
        val radius = minOf(16.dp.toPx(), arm / 2)
        val path = Path()
        // Each corner, with the directions its arms go in.
        for ((x, y, d) in listOf(
            Triple(0f, 0f, Offset(1f, 1f)), Triple(side, 0f, Offset(-1f, 1f)),
            Triple(side, side, Offset(-1f, -1f)), Triple(0f, side, Offset(1f, -1f)),
        )) {
            path.moveTo(at.x + x, at.y + y + d.y * arm)
            path.lineTo(at.x + x, at.y + y + d.y * radius)
            path.quadraticTo(at.x + x, at.y + y, at.x + x + d.x * radius, at.y + y)
            path.lineTo(at.x + x + d.x * arm, at.y + y)
        }
        fun draw(color: Color, width: Float) =
            drawPath(path, color, style = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round))
        // Seen against a white page too.
        if (part < 1f) draw(Color.Black.copy(alpha = 0.35f), 7.dp.toPx())
        draw(color, 4.dp.toPx())
    }
}
