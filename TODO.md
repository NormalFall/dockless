# Dockless
 * Flexible file_manager (.add support)
 * Flexible rules. Regex based rules
 * Clean header management for responses(API)
 * Make split crate into features

# Nodule-Portal
 * Make crate self-contained.
 * Stop forcing JWT. Use a more generic Auth handler
 * Use embassy-crypto for the hmac and sha265
 * Make auth respect more the RFC specs
 * Inject HTML to display status
 * AuthManager validate token use Result
 * Avoid conflicts with serdes macros
 * Finish restriction macro support
 * Improve password restriction(delete field data on first click)
 * use heapless instead of raw buffers(auth)
## Extra configs
 * CSS macro
 * Icon macro
 * Title macro
 * Field label macro

# Examples
 * raspberry pi pico example
 * Make esp32 example support every `esp-hal` chips
 * Esp32 complete example. Store data is persistant storage
 * Handler data example