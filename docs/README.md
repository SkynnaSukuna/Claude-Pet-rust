# Изображения README

## Что показано

- [`desktop.png`](images/desktop.png) и [`menu.png`](images/menu.png) — снимки
  работающего Windows-приложения на нейтральном фоне, обрезанные до нужной области.
- [`seasons.png`](images/seasons.png) — четыре сцены, отрисованные логикой сезонов
  и спрайтами проекта через пример `seasonal_preview`.
- [`patpat.gif`](images/patpat.gif) — 40 кадров настоящего состояния `Brain`:
  удержание PatPat, затем отпускание.
- [`harness.png`](images/harness.png) — отрисованное состояние питомца с ноутбуком.
- [`update.png`](images/update.png) — полная реплика `update`, отрисованная примером `pet_preview`.
- [`banner.png`](images/banner.png) — оформление README со спрайтом из приложения.

Галерея и демонстрации поведения используют однотонный фон для читаемости.
Снимки экрана не содержат окон с личными данными. Источник ладони PatPat и его
условия использования указаны в [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES.md).

## Повторная генерация превью

Из корня репозитория в Windows:

```powershell
cargo run --locked --example seasonal_preview -- target/readme-preview/seasons
cargo run --locked --example pet_preview -- target/readme-preview/pet
python -m pip install Pillow==12.3.0
python scripts/render-readme.py
```

Python и Pillow нужны только для подготовки иллюстраций и ресурса ладони.
Для сборки или запуска приложения они не требуются. Скрипт оформления использует
шрифты Segoe UI из Windows. Снимки `desktop.png` и `menu.png` он не меняет;
при обновлении интерфейса их нужно сделать заново с работающего приложения.

Проверка встроенного ресурса ладони без его изменения:

```powershell
python scripts/rebuild-patpat.py --check
```

Для намеренного восстановления `src/patpat-hand.rgba` из исходного PNG запустите
ту же команду без `--check`. Алгоритм, размеры и контрольные суммы задокументированы
в уведомлениях о сторонних компонентах.
