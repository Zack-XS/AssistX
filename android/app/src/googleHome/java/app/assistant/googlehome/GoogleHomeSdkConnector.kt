package app.assistant.googlehome

import androidx.activity.ComponentActivity
import app.assistant.GoogleHomeBackend
import com.google.home.ConsentScreenOptions
import com.google.home.FactoryRegistry
import com.google.home.ForcePermissionFlow
import com.google.home.Home
import com.google.home.HomeClient
import com.google.home.HomeConfig
import com.google.home.HomeDevice
import com.google.home.PermissionsResultStatus
import com.google.home.PermissionsState
import com.google.home.Structure
import com.google.home.matter.standard.BooleanState
import com.google.home.matter.standard.ColorTemperatureLightDevice
import com.google.home.matter.standard.ContactSensorDevice
import com.google.home.matter.standard.DimmableLightDevice
import com.google.home.matter.standard.ExtendedColorLightDevice
import com.google.home.matter.standard.GenericSwitchDevice
import com.google.home.matter.standard.LevelControl
import com.google.home.matter.standard.LevelControlTrait
import com.google.home.matter.standard.OccupancySensorDevice
import com.google.home.matter.standard.OnOff
import com.google.home.matter.standard.OnOffLightDevice
import com.google.home.matter.standard.OnOffLightSwitchDevice
import com.google.home.matter.standard.OnOffPluginUnitDevice
import com.google.home.matter.standard.OnOffSensorDevice
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject

/** Compiled only with `-PgoogleHomeSdk=true`; see docs/plugins/google-home.md. */
class GoogleHomeSdkConnector : GoogleHomeBackend {
    private lateinit var activity: ComponentActivity
    private lateinit var client: HomeClient
    @Volatile private var permission = false

    override fun attach(activity: ComponentActivity) {
        this.activity = activity
        val types = listOf(
            ColorTemperatureLightDevice, ContactSensorDevice, DimmableLightDevice,
            ExtendedColorLightDevice, GenericSwitchDevice, OccupancySensorDevice,
            OnOffLightDevice, OnOffLightSwitchDevice, OnOffPluginUnitDevice, OnOffSensorDevice,
        )
        val traits = listOf(OnOff, LevelControl, BooleanState)
        val config = HomeConfig(
            coroutineContext = Dispatchers.IO,
            factoryRegistry = FactoryRegistry(types = types, traits = traits),
            homePlatformScope = HomeConfig.HomePlatformScope.HOME_PLATFORM_SCOPE_VERSION_1,
        )
        client = Home.getClient(activity.applicationContext, homeConfig = config)
        client.registerActivityResultCallerForPermissions(activity)
        CoroutineScope(Dispatchers.IO).launch {
            permission = client.hasPermissions().first() == PermissionsState.GRANTED
        }
    }

    override fun state(): JSONObject = JSONObject()
        .put("sdk", true)
        .put("connected", permission)
        .put("scope", "home.platform.selected.devices")

    override fun requestPermission(done: (JSONObject) -> Unit) {
        CoroutineScope(Dispatchers.Main).launch {
            try {
                val result = client.requestPermissions(
                    ForcePermissionFlow.FORCE_LAUNCH,
                    consentScreenOptions = ConsentScreenOptions(
                        structureId = null,
                        allowedStructureIds = emptyList(),
                        isAllowStructureChange = true,
                    ),
                )
                permission = result.status == PermissionsResultStatus.SUCCESS
                done(state().put("error", result.errorMessage ?: ""))
            } catch (e: Exception) {
                permission = false
                done(state().put("error", e.message ?: "Google Home permission failed"))
            }
        }
    }

    override fun devices(): JSONArray = runBlocking(Dispatchers.IO) {
        requirePermission()
        val out = JSONArray()
        for (structure in client.structures().list()) {
            val rooms = structure.rooms().list().associate { it.id.id to it.name }
            for (device in structure.devices(enableMultipartDevices = true).list()) {
                out.put(deviceJson(device, structure, rooms))
            }
        }
        out
    }

    override fun control(args: JSONObject): JSONObject = runBlocking(Dispatchers.IO) {
        requirePermission()
        val id = args.optString("device_id")
        val action = args.optString("action")
        for (structure in client.structures().list()) {
            val rooms = structure.rooms().list().associate { it.id.id to it.name }
            val device = structure.devices(enableMultipartDevices = true).list().firstOrNull { it.id.id == id } ?: continue
            val types = device.types().first()
            when (action) {
                "on", "off", "toggle" -> {
                    val trait = types.firstNotNullOfOrNull { it.trait(OnOff) }
                        ?: throw IllegalArgumentException("This device does not support on/off control")
                    when (action) { "on" -> trait.on(); "off" -> trait.off(); else -> trait.toggle() }
                }
                "set_brightness" -> {
                    val trait = types.firstNotNullOfOrNull { it.trait(LevelControl) }
                        ?: throw IllegalArgumentException("This device does not support brightness")
                    val pct = args.optDouble("value", -1.0)
                    if (pct !in 0.0..100.0) throw IllegalArgumentException("Brightness must be 0 to 100")
                    val level = (pct * 254.0 / 100.0).toInt().coerceIn(0, 254).toUByte()
                    trait.moveToLevelWithOnOff(
                        level = level,
                        transitionTime = null,
                        optionsMask = LevelControlTrait.OptionsBitmap(),
                        optionsOverride = LevelControlTrait.OptionsBitmap(),
                    )
                }
                else -> throw IllegalArgumentException("Unsupported Google Home action")
            }
            return@runBlocking JSONObject().put("device", deviceJson(device, structure, rooms))
        }
        throw IllegalArgumentException("Google Home no longer has that device")
    }

    private suspend fun deviceJson(device: HomeDevice, structure: Structure, rooms: Map<String, String>): JSONObject {
        val types = device.types().first()
        val onOff = types.firstNotNullOfOrNull { it.trait(OnOff) }
        val level = types.firstNotNullOfOrNull { it.trait(LevelControl) }
        val bool = types.firstNotNullOfOrNull { it.trait(BooleanState) }
        val caps = JSONArray()
        if (onOff != null) caps.put("on_off")
        if (level != null) caps.put("brightness")
        if (bool != null) caps.put("boolean_state")
        val state = when {
            onOff != null -> if (onOff.onOff == true) "on" else "off"
            bool != null -> if (bool.stateValue == true) "true" else "false"
            else -> "unknown"
        }
        val kind = when {
            types.any { it.factory in listOf(ColorTemperatureLightDevice, DimmableLightDevice, ExtendedColorLightDevice, OnOffLightDevice) } -> "light"
            types.any { it.factory == OnOffPluginUnitDevice } -> "outlet"
            types.any { it.factory in listOf(ContactSensorDevice, OccupancySensorDevice, OnOffSensorDevice) } -> "sensor"
            types.any { it.factory in listOf(GenericSwitchDevice, OnOffLightSwitchDevice) } -> "switch"
            else -> "device"
        }
        val connectivity = types.firstOrNull()?.metadata?.sourceConnectivity?.connectivityState?.name ?: "UNKNOWN"
        return JSONObject()
            .put("id", device.id.id)
            .put("name", device.name)
            .put("kind", kind)
            .put("room", device.roomId?.id?.let { rooms[it] } ?: "")
            .put("state", state)
            .put("online", connectivity == "ONLINE" || connectivity == "PARTIALLY_ONLINE")
            .put("capabilities", caps)
            .put("structure_id", structure.id.id)
            .put("structure_name", structure.name)
    }

    private fun requirePermission() {
        if (!permission) throw IllegalStateException("Google Home is not connected. Open Settings, Skills, Google Home and allow a home.")
    }
}
