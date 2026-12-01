# AssistX for Home Assistant

A small Home Assistant integration. It dials out to your AssistX server, so you need no VPN, no
open port and no long-lived token.

## Install

1. Copy the folder `custom_components/assistx` into your Home Assistant `config/custom_components/` folder
   (use the Samba or File editor add-on).
2. Restart Home Assistant.
3. In the AssistX app: Settings, Integrations, home-assistant, press "Connect with the Home Assistant integration". It shows an address and a token.
4. In Home Assistant: Settings, Devices & services, Add integration, AssistX. Paste both.
5. Back in the app, press "Test connection".

Home Assistant must be able to reach the AssistX server address. The server never connects to Home Assistant.

Remove it: delete the integration in Home Assistant, and remove the `home-assistant` link under Settings, Devices in the app.
