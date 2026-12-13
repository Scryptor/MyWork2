#!/bin/sh
# Остановка встроенного сервера и освобождение папки данных могут занять время.
while kill -0 "$1" 2>/dev/null; do
    /bin/sleep 0.1 || exit 1
done

# Launch Services может ещё считать завершившийся процесс открытым. Дадим
# системе до 10 секунд снять регистрацию, затем в любом случае откроем .app
# обычным способом. Принудительный новый экземпляр (-n) создаёт второй значок.
remaining=100
while [ "$remaining" -gt 0 ] && [ -n "$("$2" find "pid=$1" 2>/dev/null)" ]; do
    /bin/sleep 0.1 || exit 1
    remaining=$((remaining - 1))
done

shift 2
exec "$@"
