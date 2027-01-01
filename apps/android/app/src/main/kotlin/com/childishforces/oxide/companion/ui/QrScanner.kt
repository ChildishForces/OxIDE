// Scanning the Mac's pairing QR code with the camera. Only codes that look
// like an OxIDE invite are taken; the core reads them strictly after.

package com.childishforces.oxide.companion.ui

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.childishforces.oxide.companion.support.onMain
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors
import kotlinx.coroutines.awaitCancellation

@Composable
fun QrScanner(found: (String) -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val view = remember { PreviewView(context).apply { scaleType = PreviewView.ScaleType.FILL_CENTER } }
    val tell by rememberUpdatedState(found)
    LaunchedEffect(owner) {
        val cameras = ProcessCameraProvider.awaitInstance(context)
        // A tablet may only have one in front.
        val camera = listOf(CameraSelector.DEFAULT_BACK_CAMERA, CameraSelector.DEFAULT_FRONT_CAMERA)
            .firstOrNull { cameras.hasCamera(it) } ?: return@LaunchedEffect
        val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
        val reads = Executors.newSingleThreadExecutor()
        var done = false
        val analysis = ImageAnalysis.Builder()
            .setResolutionSelector(
                ResolutionSelector.Builder().setResolutionStrategy(
                    ResolutionStrategy(
                        android.util.Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)).build())
            .build()
        analysis.setAnalyzer(reads) { image ->
            val text = image.use(::qrCode)
            if (text != null && text.startsWith("oxide-companion:pair?")) onMain {
                if (!done) {
                    done = true
                    tell(text)
                }
            }
        }
        try {
            cameras.bindToLifecycle(owner, camera, preview, analysis)
            awaitCancellation()
        } finally {
            analysis.clearAnalyzer()
            cameras.unbind(preview, analysis)
            reads.shutdown()
        }
    }
    AndroidView({ view }, modifier)
}

private val hints = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.CHARACTER_SET to "UTF-8")

/** The QR code in the camera's picture, if there's one: any way up. */
private fun qrCode(image: ImageProxy): String? {
    val plane = image.planes[0]
    val luminance = ByteArray(plane.buffer.remaining()).also { plane.buffer.get(it) }
    // The last row may come without its padding.
    val height = minOf(image.height, luminance.size / plane.rowStride)
    val source = PlanarYUVLuminanceSource(
        luminance, plane.rowStride, height, 0, 0, minOf(image.width, plane.rowStride), height, false)
    for (s in listOf(source, source.invert())) {
        try {
            return QRCodeReader().decode(BinaryBitmap(HybridBinarizer(s)), hints).text
        } catch (_: ReaderException) {
            // None in this picture.
        }
    }
    return null
}
