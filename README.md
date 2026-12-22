# Batería G435

Muestra junto al reloj de Windows cuánta batería les queda a los **Logitech G435** conectados por su dongle Lightspeed. G HUB no los soporta.

> **Versión de prueba.** El protocolo se comprobó en un dongle `046D:0ACB` con Windows 11, pero la lectura desde esta app aún no se ha probado con el hardware. Por eso la lectura automática viene apagada.

## Qué hace

- Porcentaje en el icono; horas restantes y margen de error al pasar el ratón.
- Lee sola solo tras un minuto de silencio, sin llamadas ni juegos a pantalla completa, y como máximo cada 45 minutos.
- Entre lecturas, estima según el tiempo de uso y el volumen.
- Se ajusta con el color de la luz del audífono y aprende cuánto dura tu batería.
- Avisa cuando terminas de usarlos, no en plena partida.
- No se conecta a internet. Los datos se guardan en la carpeta `datos`, junto al programa.

## Antes de usarla

- **Cada lectura corta el sonido y el micrófono**, entre 0,6 y 2,5 segundos aproximadamente. El dongle solo da la batería en su modo "bootloader".
- El dongle puede dejar de responder. Se arregla desconectándolo y volviéndolo a conectar.
- La app no escribe en el firmware y solo puede enviar una lista cerrada de comandos conocidos. Aun así, úsala bajo tu responsabilidad.
- El voltaje es real; **el porcentaje es una estimación**.
- No sabe al instante si los estás cargando: lo nota en la siguiente lectura.
- Solo admite el dongle `046D:0ACB`. El modelo nuevo, `046D:0ADF`, no funciona.

## Compilar

Necesitas [Rust](https://rustup.rs) y las herramientas de compilación de C++ de Microsoft.

```powershell
cargo test
cargo build --release
```

El programa queda en `target\release\g435-bateria.exe`.

## Créditos

La comunicación con el dongle y la curva de batería se basan en [G435 Hub](https://github.com/minchiki/g435-hub) y [logitech-g435-battery](https://github.com/deddroid/logitech-g435-battery), ambos con licencia MIT, y en la [investigación de endes](https://dev.to/endes/usb-hid-down-the-rabbit-hole-logitech-g435-dongle-33if). El aviso de licencia está en [TERCEROS.txt](TERCEROS.txt).

Proyecto no oficial, sin relación con Logitech.

## Autores

- [jeronimoliveros23-maker](https://github.com/jeronimoliveros23-maker)
- [jerorhp-netizen](https://github.com/jerorhp-netizen)

Licencia [MIT](LICENSE).
