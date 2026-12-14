// Interactive benchmark of owned windows only. The supervisor must obtain
// permission to use the input desktop before passing --interactive-desktop.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <shellscalingapi.h>
#include <d3d11.h>
#include <dxgi.h>
#include <dwmapi.h>
#include <roapi.h>
#include <UIAutomation.h>
#include <psapi.h>
#include <wincodec.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Foundation.Metadata.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cwchar>
#include <functional>
#include <iostream>
#include <memory>
#include <sstream>
#include <string>
#include <utility>
#include <vector>
using namespace winrt;
using namespace winrt::Windows::Graphics::Capture;
using namespace winrt::Windows::Graphics::DirectX;

static constexpr int CLIENT_WIDTH_DIP = 1240;
static constexpr int CLIENT_HEIGHT_DIP = 800;

// UI Automation gives up on a provider after 2 s by default (UIA_E_TIMEOUT).
// Under heavy machine load Task Manager's UI thread stays busy for longer, so
// queries wait as long as a measurement would.
static HRESULT create_automation(com_ptr<IUIAutomation>& automation) {
    com_ptr<IUIAutomation2> extended;
    const HRESULT made = CoCreateInstance(CLSID_CUIAutomation8, nullptr, CLSCTX_INPROC_SERVER, __uuidof(IUIAutomation2), extended.put_void());
    if (FAILED(made) || !extended) return FAILED(made) ? made : E_NOINTERFACE;
    extended->put_ConnectionTimeout(15000);
    extended->put_TransactionTimeout(30000);
    automation = extended;
    return S_OK;
}

static std::string utf8(const std::wstring& s) {
    if (s.empty()) return {};
    int n = WideCharToMultiByte(CP_UTF8, 0, s.data(), int(s.size()), nullptr, 0, nullptr, nullptr);
    std::string out(n, 0);
    WideCharToMultiByte(CP_UTF8, 0, s.data(), int(s.size()), out.data(), n, nullptr, nullptr);
    return out;
}
static std::wstring wide(const std::string& s) {
    if (s.empty()) return {};
    int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), nullptr, 0);
    std::wstring out(n, 0);
    MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), out.data(), n);
    return out;
}
static std::string json(const std::string& s) {
    std::string out = "\"";
    for (unsigned char c : s) {
        if (c == '"' || c == '\\') { out += '\\'; out += char(c); }
        else if (c < 32) { char b[8]; sprintf_s(b, "\\u%04x", c); out += b; }
        else out += char(c);
    }
    return out + '"';
}
static void require(bool condition, const char* message) { if (!condition) throw std::runtime_error(message); }
static long long now() {
    LARGE_INTEGER v{}, f{};
    QueryPerformanceCounter(&v);
    QueryPerformanceFrequency(&f);
    return (v.QuadPart / f.QuadPart) * 10000000 + (v.QuadPart % f.QuadPart) * 10000000 / f.QuadPart;
}
static void pause(unsigned ms) {
    Sleep(ms);
    require(!(GetAsyncKeyState(VK_ESCAPE) & 0x8000), "cancelled with Escape");
}
static bool benchmark_vm() {
    wchar_t manufacturer[256]{};
    DWORD size = sizeof manufacturer;
    if (RegGetValueW(HKEY_LOCAL_MACHINE, L"HARDWARE\\DESCRIPTION\\System\\BIOS", L"SystemManufacturer", RRF_RT_REG_SZ, nullptr, manufacturer, &size) != ERROR_SUCCESS) return false;
    return std::wstring(manufacturer).find(L"QEMU") != std::wstring::npos;
}
static std::string registry_text(const wchar_t* key, const wchar_t* name) {
    wchar_t value[512]{};
    DWORD size = sizeof value;
    return RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, nullptr, value, &size) == ERROR_SUCCESS ? utf8(value) : "";
}
static int primary_monitor_dpi() {
    UINT dpiX = 0, dpiY = 0;
    const HMONITOR monitor = MonitorFromPoint({0, 0}, MONITOR_DEFAULTTOPRIMARY);
    if (monitor && SUCCEEDED(GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &dpiX, &dpiY)) && dpiX > 0) return int(dpiX);
    const int sys = int(GetDpiForSystem());
    return sys > 0 ? sys : 96;
}
static std::string primary_gpu_name() {
    com_ptr<IDXGIFactory1> factory;
    if (FAILED(CreateDXGIFactory1(__uuidof(IDXGIFactory1), factory.put_void())) || !factory) return "";
    std::string fallback;
    for (UINT i = 0;; i++) {
        com_ptr<IDXGIAdapter1> adapter;
        if (factory->EnumAdapters1(i, adapter.put()) == DXGI_ERROR_NOT_FOUND || !adapter) break;
        DXGI_ADAPTER_DESC1 desc{};
        if (FAILED(adapter->GetDesc1(&desc))) continue;
        const auto name = utf8(desc.Description);
        if (name.empty()) continue;
        if (!(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) return name;
        if (fallback.empty()) fallback = name;
    }
    return fallback;
}

struct Area { int x = 0, y = 0, w = 0, h = 0; };
struct Image { int w = 0, h = 0; long long time = 0; std::vector<unsigned char> pixels; };

static int dip_px(int dip, int dpi) {
    return dip >= 0 ? (dip * dpi + 48) / 96 : -((-dip * dpi + 48) / 96);
}
static Area dip_area(Area a, int dpi) {
    const int x0 = dip_px(a.x, dpi), y0 = dip_px(a.y, dpi);
    const int x1 = dip_px(a.x + a.w, dpi), y1 = dip_px(a.y + a.h, dpi);
    return {x0, y0, std::max(1, x1 - x0), std::max(1, y1 - y0)};
}
static int row_height_px(int rowDip, int dpi) {
    return std::max(1, dip_px(rowDip, dpi));
}
static std::vector<Area> fallback_rows(Area body, int rowDip, int dpi) {
    const int h = row_height_px(rowDip, dpi);
    std::vector<Area> rows;
    for (int y = body.y; y + int(h * .7) < body.y + body.h; y += h)
        rows.push_back({body.x, y, body.w, std::min(h, body.y + body.h - y)});
    return rows;
}
static int row_index_at(const std::vector<Area>& rows, int bodyY, int rowStridePx, int y) {
    if (!rows.empty()) {
        if (y < rows.front().y || y >= rows.back().y + rows.back().h) return -1;
        int best = -1, bestDist = 1000000;
        for (size_t i = 0; i < rows.size(); i++) {
            if (y >= rows[i].y && y < rows[i].y + rows[i].h) return int(i);
            const int center = rows[i].y + rows[i].h / 2;
            const int dist = std::abs(y - center);
            if (dist < bestDist) { bestDist = dist; best = int(i); }
        }
        return best;
    }
    return y < bodyY || rowStridePx <= 0 ? -1 : (y - bodyY) / rowStridePx;
}

static std::string outputRoot = "target/interaction-tools";
static std::string artifact(const std::string& name) { return outputRoot + '/' + name; }

class Capture {
    Direct3D11CaptureFramePool pool{nullptr};
    GraphicsCaptureSession session{nullptr};
    com_ptr<ID3D11Device> device;
    com_ptr<ID3D11DeviceContext> context;
    com_ptr<ID3D11Texture2D> staging;
    int width = 0, height = 0;
    bool supportsInterval = false, secondaryWindows = false;
    Image last;
    Image read(Direct3D11CaptureFrame frame) {
        auto size = frame.ContentSize();
        auto access = frame.Surface().as<::Windows::Graphics::DirectX::Direct3D11::IDirect3DDxgiInterfaceAccess>();
        com_ptr<ID3D11Texture2D> texture;
        check_hresult(access->GetInterface(__uuidof(ID3D11Texture2D), texture.put_void()));
        D3D11_TEXTURE2D_DESC desc{};
        texture->GetDesc(&desc);
        if (size.Width <= 0 || size.Height <= 0 || size.Width > int(desc.Width) || size.Height > int(desc.Height)) { frame.Close(); return {}; }
        if (width != int(desc.Width) || height != int(desc.Height)) {
            desc.Usage = D3D11_USAGE_STAGING; desc.BindFlags = 0; desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ; desc.MiscFlags = 0; staging = nullptr;
            check_hresult(device->CreateTexture2D(&desc, nullptr, staging.put())); width = int(desc.Width); height = int(desc.Height);
        }
        context->CopyResource(staging.get(), texture.get());
        D3D11_MAPPED_SUBRESOURCE mapped{};
        check_hresult(context->Map(staging.get(), 0, D3D11_MAP_READ, 0, &mapped));
        Image out{size.Width, size.Height, frame.SystemRelativeTime().count(), {}};
        out.pixels.resize(size_t(out.w) * out.h * 4);
        for (int y = 0; y < out.h; y++)
            memcpy(out.pixels.data() + size_t(y) * out.w * 4, (BYTE*)mapped.pData + size_t(y) * mapped.RowPitch, size_t(out.w) * 4);
        context->Unmap(staging.get(), 0);
        frame.Close();
        last = out;
        return out;
    }
public:
    ~Capture() { stop(); }
    bool active() const { return session != nullptr; }
    void stop() {
        if (session) session.Close();
        if (pool) pool.Close();
        session = nullptr; pool = nullptr; staging = nullptr; width = height = 0; last = {};
    }
    void prepare() {
        if (device) return;
        auto result = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, device.put(), nullptr, context.put());
        if (FAILED(result)) check_hresult(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, nullptr, 0, D3D11_SDK_VERSION, device.put(), nullptr, context.put()));
        (void)get_activation_factory<GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
        supportsInterval = winrt::Windows::Foundation::Metadata::ApiInformation::IsPropertyPresent(L"Windows.Graphics.Capture.GraphicsCaptureSession", L"MinUpdateInterval");
        secondaryWindows = winrt::Windows::Foundation::Metadata::ApiInformation::IsPropertyPresent(L"Windows.Graphics.Capture.GraphicsCaptureSession", L"IncludeSecondaryWindows");
    }
    void start(HWND hwnd) {
        stop(); prepare();
        com_ptr<::IInspectable> raw;
        check_hresult(CreateDirect3D11DeviceFromDXGIDevice(device.as<IDXGIDevice>().get(), raw.put()));
        auto interop = get_activation_factory<GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
        GraphicsCaptureItem item{nullptr};
        check_hresult(interop->CreateForWindow(hwnd, guid_of<GraphicsCaptureItem>(), put_abi(item)));
        pool = Direct3D11CaptureFramePool::CreateFreeThreaded(raw.as<Direct3D11::IDirect3DDevice>(), DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, item.Size());
        session = pool.CreateCaptureSession(item);
        session.IsCursorCaptureEnabled(false);
        if (secondaryWindows) session.IncludeSecondaryWindows(true);
        if (supportsInterval) session.MinUpdateInterval(winrt::Windows::Foundation::TimeSpan{0});
        session.StartCapture();
    }
    Image next(unsigned timeout = 2000) {
        const auto deadline = now() + timeout * 10000LL;
        while (now() < deadline) {
            auto frame = pool.TryGetNextFrame();
            if (!frame) { pause(2); continue; }
            auto image = read(frame);
            if (image.w) return image;
        }
        throw std::runtime_error("window capture timed out");
    }
    Image latest() {
        Direct3D11CaptureFrame newest{nullptr};
        while (auto frame = pool.TryGetNextFrame()) { if (newest) newest.Close(); newest = frame; }
        if (newest) { auto image = read(newest); if (image.w) return image; }
        return last.w ? last : next(6000);
    }
    void drain() { while (auto frame = pool.TryGetNextFrame()) frame.Close(); }
};

static void png(const std::wstring& path, const Image& image) {
    com_ptr<IWICImagingFactory> factory;
    check_hresult(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, __uuidof(IWICImagingFactory), factory.put_void()));
    com_ptr<IWICStream> stream;
    check_hresult(factory->CreateStream(stream.put()));
    check_hresult(stream->InitializeFromFilename(path.c_str(), GENERIC_WRITE));
    com_ptr<IWICBitmapEncoder> encoder;
    check_hresult(factory->CreateEncoder(GUID_ContainerFormatPng, nullptr, encoder.put()));
    check_hresult(encoder->Initialize(stream.get(), WICBitmapEncoderNoCache));
    com_ptr<IWICBitmapFrameEncode> frame;
    check_hresult(encoder->CreateNewFrame(frame.put(), nullptr));
    check_hresult(frame->Initialize(nullptr));
    check_hresult(frame->SetSize(image.w, image.h));
    WICPixelFormatGUID format = GUID_WICPixelFormat32bppBGRA;
    check_hresult(frame->SetPixelFormat(&format));
    check_hresult(frame->WritePixels(image.h, image.w * 4, UINT(image.pixels.size()), const_cast<BYTE*>(image.pixels.data())));
    check_hresult(frame->Commit());
    check_hresult(encoder->Commit());
}

static int chevron_direction(const Image& image, Area crop) {
    if (crop.x < 0 || crop.y < 0 || crop.w <= 0 || crop.h <= 0 || crop.x + crop.w > image.w || crop.y + crop.h > image.h) return 0;
    const auto* cornerA = &image.pixels[(size_t(crop.y) * image.w + crop.x) * 4];
    const auto* cornerB = &image.pixels[(size_t(crop.y) * image.w + crop.x + crop.w - 1) * 4];
    const auto* background = (int(cornerA[0]) + cornerA[1] + cornerA[2] <= int(cornerB[0]) + cornerB[1] + cornerB[2]) ? cornerA : cornerB;
    std::vector<std::pair<int, int>> ink;
    for (int y = 0; y < crop.h; y++) for (int x = 0; x < crop.w; x++) {
        const auto* p = &image.pixels[(size_t(crop.y + y) * image.w + crop.x + x) * 4];
        if (std::max({abs(p[0] - background[0]), abs(p[1] - background[1]), abs(p[2] - background[2])}) >= 30) ink.emplace_back(x, y);
    }
    if (ink.size() < 3) return 0;
    double cx = 0.;
    for (auto [x, _] : ink) cx += x;
    cx /= double(ink.size());
    double sx = 0., sy = 0., sxy = 0.;
    for (auto [x, y] : ink) { const double radial = std::abs(double(x) - cx); sx += radial; sy += y; sxy += radial * y; }
    const double covariance = sxy - sx * sy / double(ink.size());
    return covariance > .1 ? 1 : covariance < -.1 ? -1 : 0;
}

struct Handle { HANDLE value = nullptr; ~Handle() { if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value); } };

class Application {
    PROCESS_INFORMATION process{};
    Handle job;
    Handle inputWrite;
    mutable bool a11yPrimed = false;
    static BOOL CALLBACK find(HWND h, LPARAM data) {
        auto self = reinterpret_cast<Application*>(data);
        DWORD pid = 0;
        GetWindowThreadProcessId(h, &pid);
        RECT r{};
        GetClientRect(h, &r);
        if (pid == self->process.dwProcessId && r.right > 500 && r.bottom > 300) self->hwnd = h;
        return TRUE;
    }
    bool uia_root(com_ptr<IUIAutomation>& automation, com_ptr<IUIAutomationElement>& root) const {
        if (!hwnd || FAILED(create_automation(automation)) || !automation) return false;
        if (FAILED(automation->ElementFromHandle(hwnd, root.put())) || !root) return false;
        if (!is_native() && !a11yPrimed) {
            com_ptr<IUIAutomationTreeWalker> walker;
            com_ptr<IUIAutomationElement> child;
            if (SUCCEEDED(automation->get_ControlViewWalker(walker.put())) && walker) {
                walker->GetFirstChildElement(root.get(), child.put());
                for (int t = 0; t < 6 && !child; t++) {
                    pause(40);
                    if (capture.active()) (void)const_cast<Capture&>(capture).latest();
                    walker->GetFirstChildElement(root.get(), child.put());
                }
            }
            a11yPrimed = true;
        }
        return true;
    }
    bool element_client_area(IUIAutomationElement* element, Area& out) const {
        if (!element || !hwnd) return false;
        RECT r{};
        POINT origin{};
        ClientToScreen(hwnd, &origin);
        if (FAILED(element->get_CurrentBoundingRectangle(&r)) || r.right <= r.left || r.bottom <= r.top) return false;
        out = {r.left - origin.x, r.top - origin.y, r.right - r.left, r.bottom - r.top};
        return true;
    }
public:
    std::wstring executable, arguments;
    HWND hwnd = nullptr;
    Capture capture;
    std::function<bool(const Image&)> finalReady;

    bool is_native() const { return executable.find(L"Taskmgr.exe") != std::wstring::npos; }
    int dpi() const { const UINT d = hwnd ? GetDpiForWindow(hwnd) : 0; return d ? int(d) : primary_monitor_dpi(); }
    int px(int dip) const { return dip_px(dip, dpi()); }
    Area px_area(Area dipArea) const { return dip_area(dipArea, dpi()); }

    Area nav_area(const wchar_t* title, Area fallback) const {
        com_ptr<IUIAutomation> automation;
        com_ptr<IUIAutomationElement> root;
        if (!uia_root(automation, root)) return fallback;
        VARIANT nameProp{};
        nameProp.vt = VT_BSTR;
        nameProp.bstrVal = SysAllocString(title);
        com_ptr<IUIAutomationCondition> nameCond;
        const HRESULT madeName = automation->CreatePropertyCondition(UIA_NamePropertyId, nameProp, nameCond.put());
        VariantClear(&nameProp);
        if (FAILED(madeName) || !nameCond) return fallback;
        com_ptr<IUIAutomationCondition> query = nameCond;
        if (!is_native()) {
            VARIANT typeProp{};
            typeProp.vt = VT_I4;
            typeProp.lVal = UIA_TabItemControlTypeId;
            com_ptr<IUIAutomationCondition> typeCond, both;
            if (SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, typeProp, typeCond.put())) && typeCond &&
                SUCCEEDED(automation->CreateAndCondition(typeCond.get(), nameCond.get(), both.put())) && both) query = both;
        } else {
            VARIANT listType{}, tabType{};
            listType.vt = tabType.vt = VT_I4;
            listType.lVal = UIA_ListItemControlTypeId;
            tabType.lVal = UIA_TabItemControlTypeId;
            com_ptr<IUIAutomationCondition> c1, c2, either, both;
            if (SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, listType, c1.put())) &&
                SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, tabType, c2.put())) &&
                SUCCEEDED(automation->CreateOrCondition(c1.get(), c2.get(), either.put())) &&
                SUCCEEDED(automation->CreateAndCondition(either.get(), nameCond.get(), both.put())) && both) query = both;
        }
        com_ptr<IUIAutomationElement> item;
        if (FAILED(root->FindFirst(TreeScope_Descendants, query.get(), item.put())) || !item) return fallback;
        Area found{};
        if (!element_client_area(item.get(), found)) return fallback;
        if (is_native()) return found.w >= px(20) && found.h >= px(20) && found.x >= 0 && found.x <= px(300) && found.y >= px(50) && found.y <= px(600) ? found : fallback;
        return found.w >= px(24) && found.h >= px(18) && found.x >= 0 && found.x <= px(650) && found.y >= px(32) && found.y <= px(120) ? found : fallback;
    }

    Area search_area(Area fallback) const {
        com_ptr<IUIAutomation> automation;
        com_ptr<IUIAutomationElement> root;
        if (!uia_root(automation, root)) return fallback;
        VARIANT typeProp{};
        typeProp.vt = VT_I4;
        typeProp.lVal = UIA_EditControlTypeId;
        com_ptr<IUIAutomationCondition> cond;
        if (FAILED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, typeProp, cond.put())) || !cond) return fallback;
        com_ptr<IUIAutomationElement> edit;
        if (FAILED(root->FindFirst(TreeScope_Descendants, cond.get(), edit.put())) || !edit) return fallback;
        Area found{};
        if (!element_client_area(edit.get(), found)) return fallback;
        return found.w >= px(120) && found.h >= px(14) && found.x >= px(180) && found.x <= px(1100) && found.y >= 0 && found.y <= px(65) ? found : fallback;
    }

    Area header_area(const wchar_t* title, Area fallback) const {
        com_ptr<IUIAutomation> automation;
        com_ptr<IUIAutomationElement> root;
        if (!uia_root(automation, root)) return fallback;
        const auto valid = [&](Area a) { return a.w >= px(24) && a.h >= px(14) && a.y >= px(70) && a.y <= px(360); };
        if (is_native()) {
            VARIANT headerType{};
            headerType.vt = VT_I4;
            headerType.lVal = UIA_HeaderControlTypeId;
            com_ptr<IUIAutomationCondition> headerCond;
            com_ptr<IUIAutomationElement> headerBar;
            if (SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, headerType, headerCond.put())) && headerCond &&
                SUCCEEDED(root->FindFirst(TreeScope_Descendants, headerCond.get(), headerBar.put())) && headerBar) {
                com_ptr<IUIAutomationCondition> trueCond;
                com_ptr<IUIAutomationElementArray> items;
                int count = 0;
                if (SUCCEEDED(automation->CreateTrueCondition(trueCond.put())) &&
                    SUCCEEDED(headerBar->FindAll(TreeScope_Children, trueCond.get(), items.put())) && items &&
                    SUCCEEDED(items->get_Length(&count))) {
                    const bool prefixMatch = std::wcscmp(title, L"Memory") == 0;
                    for (int i = 0; i < count; i++) {
                        com_ptr<IUIAutomationElement> item;
                        if (FAILED(items->GetElement(i, item.put())) || !item) continue;
                        BSTR raw = nullptr;
                        item->get_CurrentName(&raw);
                        std::wstring label = raw ? raw : L"";
                        SysFreeString(raw);
                        if (label == title || (prefixMatch && label.rfind(L"Memory", 0) == 0)) {
                            Area found{};
                            if (element_client_area(item.get(), found) && valid(found)) return found;
                        }
                    }
                }
            }
        }
        VARIANT property{};
        property.vt = VT_BSTR;
        property.bstrVal = SysAllocString(title);
        com_ptr<IUIAutomationCondition> nameCond;
        const auto made = automation->CreatePropertyCondition(UIA_NamePropertyId, property, nameCond.put());
        VariantClear(&property);
        if (FAILED(made) || !nameCond) return fallback;
        com_ptr<IUIAutomationCondition> query = nameCond;
        if (!is_native()) {
            VARIANT cellType{};
            cellType.vt = VT_I4;
            cellType.lVal = UIA_DataItemControlTypeId;
            com_ptr<IUIAutomationCondition> typeCond, both;
            if (SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, cellType, typeCond.put())) && typeCond &&
                SUCCEEDED(automation->CreateAndCondition(typeCond.get(), nameCond.get(), both.put())) && both) query = both;
        }
        com_ptr<IUIAutomationElement> heading;
        if ((FAILED(root->FindFirst(TreeScope_Descendants, query.get(), heading.put())) || !heading) && query != nameCond)
            root->FindFirst(TreeScope_Descendants, nameCond.get(), heading.put());
        Area found{};
        return heading && element_client_area(heading.get(), found) && valid(found) ? found : fallback;
    }

    std::vector<Area> table_rows(Area bodyClient, Area pidHeader) const {
        com_ptr<IUIAutomation> automation;
        com_ptr<IUIAutomationElement> root;
        std::vector<Area> rows;
        if (!uia_root(automation, root)) return rows;
        const int minY = pidHeader.y + pidHeader.h - 2;
        const int maxBottom = bodyClient.y + bodyClient.h;
        if (!is_native()) {
            VARIANT gridType{}, itemType{};
            gridType.vt = itemType.vt = VT_I4;
            gridType.lVal = UIA_DataGridControlTypeId;
            itemType.lVal = UIA_DataItemControlTypeId;
            com_ptr<IUIAutomationCondition> gridCond, itemCond;
            com_ptr<IUIAutomationElement> grid;
            com_ptr<IUIAutomationElementArray> items;
            int count = 0;
            if (SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, gridType, gridCond.put())) &&
                SUCCEEDED(automation->CreatePropertyCondition(UIA_ControlTypePropertyId, itemType, itemCond.put())) &&
                SUCCEEDED(root->FindFirst(TreeScope_Descendants, gridCond.get(), grid.put())) && grid &&
                SUCCEEDED(grid->FindAll(TreeScope_Children, itemCond.get(), items.put())) && items &&
                SUCCEEDED(items->get_Length(&count))) {
                for (int i = 0; i < count; i++) {
                    com_ptr<IUIAutomationElement> item;
                    Area a{};
                    if (SUCCEEDED(items->GetElement(i, item.put())) && element_client_area(item.get(), a)) {
                        if (a.y >= minY && a.w >= px(400) && a.h >= px(18) && a.h <= px(48) && a.y + int(a.h * .7) <= maxBottom)
                            rows.push_back({bodyClient.x, a.y, bodyClient.w, std::min(a.h, maxBottom - a.y)});
                    }
                }
                std::sort(rows.begin(), rows.end(), [](const Area& lhs, const Area& rhs) { return lhs.y < rhs.y; });
            }
            return rows;
        }
        POINT origin{};
        ClientToScreen(hwnd, &origin);
        const LONG xScreen = origin.x + pidHeader.x + pidHeader.w / 2;
        LONG yScreen = origin.y + std::max(bodyClient.y, pidHeader.y + pidHeader.h) + std::max(2, px(4));
        const LONG limitScreen = origin.y + maxBottom - std::max(4, px(8));
        for (int i = 0; i < 40 && yScreen < limitScreen; i++) {
            com_ptr<IUIAutomationElement> e;
            if (FAILED(automation->ElementFromPoint({xScreen, yScreen}, e.put())) || !e) break;
            int pid = 0;
            e->get_CurrentProcessId(&pid);
            if (DWORD(pid) != process.dwProcessId) break;
            RECT r{};
            if (FAILED(e->get_CurrentBoundingRectangle(&r)) || r.bottom <= yScreen) break;
            const int rowY = r.top - origin.y, rowH = r.bottom - r.top;
            yScreen = r.bottom + std::max(2, px(4));
            if (rowH >= px(16) && rowH <= px(45) && rowY >= minY && rowY + int(rowH * .7) <= maxBottom) {
                if (rows.empty() || rowY >= rows.back().y + rows.back().h - 1)
                    rows.push_back({bodyClient.x, rowY, bodyClient.w, std::min(rowH, maxBottom - rowY)});
            }
        }
        return rows;
    }

    int sort_direction(const Image& image) {
        if (is_native()) return pid_order();
        const auto pid = header_area(L"PID", px_area({533, 229, 64, 48}));
        return chevron_direction(image, frame_area({pid.x + pid.w - px(21), pid.y + pid.h - px(23), px(13), px(11)}));
    }

    ~Application() { stop(); }
    void activate() {
        if (SetForegroundWindow(hwnd) || GetForegroundWindow() == hwnd) return;
        const DWORD current = GetCurrentThreadId(), previous = GetWindowThreadProcessId(GetForegroundWindow(), nullptr), target = GetWindowThreadProcessId(hwnd, nullptr);
        const BOOL a = previous != current && AttachThreadInput(current, previous, TRUE);
        const BOOL b = target != current && target != previous && AttachThreadInput(current, target, TRUE);
        SetForegroundWindow(hwnd); SetFocus(hwnd);
        if (b) AttachThreadInput(current, target, FALSE);
        if (a) AttachThreadInput(current, previous, FALSE);
    }
    void stop() {
        capture.stop();
        if (process.hProcess) {
            if (inputWrite.value) { const char quit[] = "{\"exit\":true}\n"; DWORD written = 0; WriteFile(inputWrite.value, quit, sizeof quit - 1, &written, nullptr); }
            else if (hwnd) PostMessageW(hwnd, WM_CLOSE, 0, 0);
            if (WaitForSingleObject(process.hProcess, 5000) != WAIT_OBJECT_0) TerminateProcess(process.hProcess, 0);
            WaitForSingleObject(process.hProcess, 5000);
            CloseHandle(process.hProcess); CloseHandle(process.hThread);
        }
        if (inputWrite.value) { CloseHandle(inputWrite.value); inputWrite.value = nullptr; }
        process = {}; hwnd = nullptr; a11yPrimed = false;
        if (job.value) { CloseHandle(job.value); job.value = nullptr; }
    }
    // Ends the debugger relation `DEBUG_ONLY_THIS_PROCESS` created (see launch)
    // while the process is still suspended, leaving it to run on its own.
    static void detach(const PROCESS_INFORMATION& created) {
        if (DebugSetProcessKillOnExit(FALSE) && DebugActiveProcessStop(created.dwProcessId)) return;
        const auto error = GetLastError();
        TerminateProcess(created.hProcess, 1);
        throw std::runtime_error("detach from native Task Manager: " + std::to_string(error));
    }
    long long launch(bool hidden = false) {
        stop(); capture.prepare();
        job.value = CreateJobObjectW(nullptr, nullptr); require(job.value != nullptr, "create owned job");
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{}; limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        require(SetInformationJobObject(job.value, JobObjectExtendedLimitInformation, &limits, sizeof limits), "set owned job limit");
        STARTUPINFOEXW extended{}; auto& startup = extended.StartupInfo; startup.cb = sizeof startup; startup.dwFlags = STARTF_USESHOWWINDOW; startup.wShowWindow = hidden ? SW_HIDE : SW_SHOWNORMAL;
        const bool controlled = !is_native();
        Handle readInput, nullOutput; std::vector<unsigned char> attributes; HANDLE inherited[2]{};
        if (controlled) {
            SECURITY_ATTRIBUTES security{sizeof security, nullptr, TRUE};
            require(CreatePipe(&readInput.value, &inputWrite.value, &security, 0), "create owned exit pipe");
            require(SetHandleInformation(inputWrite.value, HANDLE_FLAG_INHERIT, 0), "keep exit writer private");
            nullOutput.value = CreateFileW(L"NUL", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &security, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
            require(nullOutput.value != INVALID_HANDLE_VALUE, "open null output");
            SIZE_T bytes = 0; InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes); attributes.resize(bytes); extended.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(attributes.data());
            require(InitializeProcThreadAttributeList(extended.lpAttributeList, 1, 0, &bytes), "initialize child handle list");
            inherited[0] = readInput.value; inherited[1] = nullOutput.value;
            const auto assigned = UpdateProcThreadAttribute(extended.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited, sizeof inherited, nullptr, nullptr);
            if (!assigned) { DeleteProcThreadAttributeList(extended.lpAttributeList); throw std::runtime_error("restrict inherited child handles"); }
            startup.cb = sizeof extended; startup.dwFlags |= STARTF_USESTDHANDLES; startup.hStdInput = readInput.value; startup.hStdOutput = startup.hStdError = nullOutput.value;
        }
        std::wstring command = L"\"" + executable + L"\" " + arguments;
        const auto began = now();
        // A Task Manager replacement (Argus's own included) registers an IFEO
        // debugger for Taskmgr.exe, which would start the replacement instead.
        // Creating the process as its debugger skips IFEO, the same way Argus
        // opens the native Task Manager; the probe detaches before it runs.
        const DWORD bypass = controlled ? 0 : DEBUG_ONLY_THIS_PROCESS;
        const auto created = CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, controlled, CREATE_SUSPENDED | bypass | (controlled ? EXTENDED_STARTUPINFO_PRESENT : 0), nullptr, nullptr, &startup, &process);
        if (controlled) DeleteProcThreadAttributeList(extended.lpAttributeList);
        require(created, "launch target");
        if (!AssignProcessToJobObject(job.value, process.hProcess)) { TerminateProcess(process.hProcess, 1); throw std::runtime_error("assign owned process"); }
        require(SetPriorityClass(process.hProcess, NORMAL_PRIORITY_CLASS) != 0, "set target launch priority");
        PROCESS_POWER_THROTTLING_STATE power{PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, 0};
        require(SetProcessInformation(process.hProcess, ProcessPowerThrottling, &power, sizeof power), "disable target EcoQoS");
        if (bypass) detach(process);
        ResumeThread(process.hThread);
        while (!hwnd && now() - began < 300000000LL) {
            EnumWindows(find, reinterpret_cast<LPARAM>(this));
            if (!hwnd && WaitForSingleObject(process.hProcess, 0) == WAIT_OBJECT_0) { DWORD code = 0; GetExitCodeProcess(process.hProcess, &code); throw std::runtime_error("target exited before creating its main window: " + std::to_string(code)); }
            pause(2);
        }
        require(hwnd != nullptr, "main window not created");
        if (hidden) ShowWindow(hwnd, SW_SHOWNORMAL);
        while (!IsWindowVisible(hwnd) && now() - began < 300000000LL) pause(2);
        require(IsWindowVisible(hwnd), "main window did not become visible");
        pause(20);
        RECT work{0, 0, 1920, 1080};
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
        for (int pass = 0; pass < 2; pass++) {
            const int targetDpi = dpi();
            const int targetW = dip_px(CLIENT_WIDTH_DIP, targetDpi), targetH = dip_px(CLIENT_HEIGHT_DIP, targetDpi);
            RECT rect{}, client{};
            GetWindowRect(hwnd, &rect); GetClientRect(hwnd, &client);
            const int winW = (rect.right - rect.left) + targetW - client.right;
            const int winH = (rect.bottom - rect.top) + targetH - client.bottom;
            const int posX = work.left + std::max(8, std::min(80, int(work.right - work.left - winW) / 2));
            const int posY = work.top + std::max(8, std::min(60, int(work.bottom - work.top - winH) / 2));
            if (std::abs(client.right - targetW) > 1 || std::abs(client.bottom - targetH) > 1 ||
                rect.left < work.left || rect.top < work.top || rect.right > work.right || rect.bottom > work.bottom) {
                SetWindowPos(hwnd, nullptr, posX, posY, winW, winH, SWP_NOZORDER | SWP_NOACTIVATE);
                if (pass == 0) pause(20);
            } else break;
        }
        RECT finalClient{};
        GetClientRect(hwnd, &finalClient);
        const int finalDpi = dpi();
        require(std::abs(finalClient.right - dip_px(CLIENT_WIDTH_DIP, finalDpi)) <= 2 &&
                std::abs(finalClient.bottom - dip_px(CLIENT_HEIGHT_DIP, finalDpi)) <= 2,
            "client area did not match 1240x800 DIP");
        if (!is_native()) SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        activate(); capture.start(hwnd);
        return began;
    }
    void foreground() {
        DWORD pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &pid);
        if (pid != process.dwProcessId) throw std::runtime_error("focus left the owned test window; expected PID " + std::to_string(process.dwProcessId) + " observed " + std::to_string(pid));
    }
    bool responsive() { DWORD_PTR value = 0; return SendMessageTimeoutW(hwnd, WM_NULL, 0, 0, SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, &value) != 0; }
    void finish_display() {
        require(hwnd && IsWindow(hwnd), "target window closed before final verification");
        if (IsIconic(hwnd) || !IsWindowVisible(hwnd)) { ShowWindow(hwnd, SW_RESTORE); activate(); }
        neutral();
        const auto deadline = now() + 150000000LL;
        while (now() < deadline) {
            try {
                auto image = capture.latest();
                int populated = 0;
                for (int band = 1; band < 6; band++) {
                    int ink = 0;
                    for (int y = band * image.h / 6; y + 2 < (band + 1) * image.h / 6; y += 3)
                        for (int x = px(10); x + 2 < image.w - px(10); x += 3) {
                            size_t p = (size_t(y) * image.w + x) * 4, q = p + size_t(image.w) * 8;
                            const int horizontal = std::max({abs(image.pixels[p] - image.pixels[p + 8]), abs(image.pixels[p + 1] - image.pixels[p + 9]), abs(image.pixels[p + 2] - image.pixels[p + 10])});
                            const int vertical = std::max({abs(image.pixels[p] - image.pixels[q]), abs(image.pixels[p + 1] - image.pixels[q + 1]), abs(image.pixels[p + 2] - image.pixels[q + 2])});
                            ink += horizontal >= 25 && vertical >= 25;
                        }
                    populated += ink >= 30;
                }
                if ((finalReady ? finalReady(image) : populated >= 3) && responsive()) {
                    pause(1000);
                    auto confirmed = capture.latest();
                    if ((!finalReady || finalReady(confirmed)) && responsive()) {
                        png(wide(artifact(std::to_string(GetCurrentProcessId()) + "-final.png")), confirmed);
                        return;
                    }
                }
            } catch (const hresult_error&) {}
            pause(100);
        }
        throw std::runtime_error("final window did not recover before the bounded cleanup deadline");
    }
    void wait_content() {
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); activate();
        const auto deadline = now() + 600000000LL;
        int consecutive = 0, maxConsecutive = 0, maxPopulated = 0, replies = 0, attempts = 0;
        while (now() < deadline) {
            auto image = capture.latest();
            int populated = 0;
            for (int band = 1; band < 6; band++) {
                int ink = 0;
                for (int y = band * image.h / 6; y + 2 < (band + 1) * image.h / 6; y += 3)
                    for (int x = px(55); x + 2 < image.w - px(10); x += 3) {
                        size_t p = (size_t(y) * image.w + x) * 4, q = p + size_t(image.w) * 8;
                        int h = std::max({abs(image.pixels[p] - image.pixels[p + 8]), abs(image.pixels[p + 1] - image.pixels[p + 9]), abs(image.pixels[p + 2] - image.pixels[p + 10])});
                        int v = std::max({abs(image.pixels[p] - image.pixels[q]), abs(image.pixels[p + 1] - image.pixels[q + 1]), abs(image.pixels[p + 2] - image.pixels[q + 2])});
                        ink += h >= 25 && v >= 25;
                    }
                populated += ink >= 20;
            }
            const bool replied = responsive();
            attempts++; replies += replied; maxPopulated = std::max(maxPopulated, populated);
            consecutive = populated >= 3 && replied ? consecutive + 1 : 0;
            maxConsecutive = std::max(maxConsecutive, consecutive);
            if (consecutive >= 2) { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); activate(); return; }
            pause(50);
        }
        std::cerr << "warmup: populated=" << maxPopulated << " consecutive=" << maxConsecutive << " replies=" << replies << '/' << attempts << "\n";
        throw std::runtime_error("window content did not become complete and responsive");
    }
    long long click_px(int x, int y) {
        const bool native = is_native();
        const bool search = x >= px(360) && x <= px(860) && y >= px(4) && y <= px(56);
        const bool allowed = search || (native
            ? ((x < px(60) && y >= px(740) && y <= px(800)) || (x < px(300) && y >= px(65) && y <= px(560)) || (x < px(1230) && y >= px(92) && y <= px(790)))
            : ((x <= px(650) && y >= px(32) && y <= px(105)) || (x <= px(800) && y >= px(195) && y <= px(785))));
        require(allowed, "click lies outside benchmark navigation/table regions");
        foreground();
        POINT p{x, y};
        ClientToScreen(hwnd, &p);
        DWORD hit = 0;
        GetWindowThreadProcessId(WindowFromPoint(p), &hit);
        if (hit != process.dwProcessId) {
            png(wide(artifact("blocked-window.png")), capture.latest());
            throw std::runtime_error("target point is obscured; expected PID " + std::to_string(process.dwProcessId) + " observed " + std::to_string(hit));
        }
        require(SetCursorPos(p.x, p.y), "position owned input");
        pause(20);
        POINT actual{}, physical{};
        GetCursorPos(&actual); GetPhysicalCursorPos(&physical);
        if (actual.x != p.x || actual.y != p.y) {
            RECT clip{};
            GetClipCursor(&clip);
            throw std::runtime_error("pointer mismatch; requested=" + std::to_string(p.x) + "," + std::to_string(p.y) + " actual=" + std::to_string(actual.x) + "," + std::to_string(actual.y) + " physical=" + std::to_string(physical.x) + "," + std::to_string(physical.y) + " clip=" + std::to_string(clip.left) + "," + std::to_string(clip.top) + "," + std::to_string(clip.right) + "," + std::to_string(clip.bottom) + " dpi=" + std::to_string(GetDpiForWindow(hwnd)));
        }
        INPUT inputs[2]{};
        inputs[0].type = inputs[1].type = INPUT_MOUSE;
        inputs[0].mi.dwFlags = MOUSEEVENTF_LEFTDOWN;
        inputs[1].mi.dwFlags = MOUSEEVENTF_LEFTUP;
        const auto began = now();
        require(SendInput(2, inputs, sizeof(INPUT)) == 2, "send owned click");
        return began;
    }
    long long input_space(bool erase = false) {
        foreground();
        INPUT keys[2]{};
        keys[0].type = keys[1].type = INPUT_KEYBOARD;
        if (erase) { keys[0].ki.wVk = keys[1].ki.wVk = VK_BACK; keys[1].ki.dwFlags = KEYEVENTF_KEYUP; }
        else { keys[0].ki.wScan = keys[1].ki.wScan = L' '; keys[0].ki.dwFlags = KEYEVENTF_UNICODE; keys[1].ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP; }
        const auto began = now();
        require(SendInput(2, keys, sizeof(INPUT)) == 2, "send search input probe");
        return began;
    }
    void focus_search_px(int x, int y, Area underlineClient) {
        const auto clicked = click_px(x, y);
        POINT point{x, y};
        ClientToScreen(hwnd, &point);
        if (!is_native()) {
            const auto underline = frame_area(underlineClient);
            const auto deadline = now() + 50000000LL;
            const size_t minAccent = size_t(std::max(180, px(180)));
            while (now() < deadline) {
                auto frame = capture.latest();
                size_t accent = 0;
                const int y0 = std::max(0, underline.y), y1 = std::min(frame.h, underline.y + underline.h);
                const int x0 = std::max(0, underline.x), x1 = std::min(frame.w, underline.x + underline.w);
                for (int yy = y0; yy < y1; yy++) for (int xx = x0; xx < x1; xx++) {
                    const auto* p = &frame.pixels[(size_t(yy) * frame.w + xx) * 4];
                    accent += p[0] >= 140 && p[1] >= 120 && int(p[0]) - p[2] >= 35;
                }
                if (frame.time >= clicked && accent >= minAccent) return;
                pause(10);
            }
            throw std::runtime_error("search focus underline was not presented");
        }
        com_ptr<IUIAutomation> automation;
        check_hresult(create_automation(automation));
        const auto deadline = now() + 50000000LL;
        while (now() < deadline) {
            com_ptr<IUIAutomationElement> element;
            check_hresult(automation->GetFocusedElement(element.put()));
            if (element) {
                int pid = 0; CONTROLTYPEID type = 0; BOOL focused = FALSE; RECT bounds{};
                element->get_CurrentProcessId(&pid); element->get_CurrentControlType(&type); element->get_CurrentHasKeyboardFocus(&focused); element->get_CurrentBoundingRectangle(&bounds);
                if (DWORD(pid) == process.dwProcessId && type == UIA_EditControlTypeId && focused && PtInRect(&bounds, point)) return;
            }
            capture.latest();
            pause(10);
        }
        throw std::runtime_error("search edit did not receive keyboard focus");
    }
    void neutral() { POINT p{px(36), px(16)}; ClientToScreen(hwnd, &p); SetCursorPos(p.x, p.y); }
    Area frame_area(Area area) const {
        RECT r{};
        POINT p{};
        if (FAILED(DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &r, sizeof r))) GetWindowRect(hwnd, &r);
        ClientToScreen(hwnd, &p);
        area.x += p.x - r.left;
        area.y += p.y - r.top;
        return area;
    }
    long long reopen() {
        STARTUPINFOW si{}; si.cb = sizeof si;
        PROCESS_INFORMATION child{};
        std::wstring cmd = L"\"" + executable + L"\" " + arguments;
        const auto began = now();
        // The second Task Manager hands over to the running one; it must skip
        // a replacement's IFEO debugger just like the first (see launch).
        const DWORD bypass = is_native() ? DEBUG_ONLY_THIS_PROCESS : 0;
        require(CreateProcessW(executable.c_str(), cmd.data(), nullptr, nullptr, FALSE, CREATE_SUSPENDED | bypass, nullptr, nullptr, &si, &child), "launch resident reopen");
        if (!AssignProcessToJobObject(job.value, child.hProcess)) { TerminateProcess(child.hProcess, 1); CloseHandle(child.hThread); CloseHandle(child.hProcess); throw std::runtime_error("assign resident reopen"); }
        if (bypass) {
            try { detach(child); }
            catch (...) { CloseHandle(child.hThread); CloseHandle(child.hProcess); throw; }
        }
        ResumeThread(child.hThread);
        CloseHandle(child.hThread); CloseHandle(child.hProcess);
        return began;
    }
    int pid_order() {
        com_ptr<IUIAutomation> automation;
        check_hresult(create_automation(automation));
        com_ptr<IUIAutomationElement> root;
        check_hresult(automation->ElementFromHandle(hwnd, root.put()));
        const Area pidClient = header_area(L"PID", {});
        if (pidClient.w <= 0) return 0;
        POINT origin{};
        ClientToScreen(hwnd, &origin);
        const RECT header{origin.x + pidClient.x, origin.y + pidClient.y, origin.x + pidClient.x + pidClient.w, origin.y + pidClient.y + pidClient.h};
        RECT bounds{};
        root->get_CurrentBoundingRectangle(&bounds);
        std::vector<unsigned long long> rows;
        const LONG step = std::max(4, px(8));
        LONG y = header.bottom + step;
        for (int i = 0; i < 10 && y < bounds.bottom; i++) {
            com_ptr<IUIAutomationElement> e;
            check_hresult(automation->ElementFromPoint({(header.left + header.right) / 2, y}, e.put()));
            if (!e) return 0;
            int pid = 0;
            e->get_CurrentProcessId(&pid);
            if (DWORD(pid) != process.dwProcessId) return 0;
            RECT r{};
            e->get_CurrentBoundingRectangle(&r);
            if (r.bottom <= y) return 0;
            y = r.bottom + step;
            if (r.right <= r.left || r.top < header.bottom - 2 || r.left < header.left - 2 || r.right > header.right + 2) continue;
            BSTR name = nullptr;
            e->get_CurrentName(&name);
            std::wstring value = name ? name : L"";
            SysFreeString(name);
            if (!value.empty() && value.size() <= 10 && std::all_of(value.begin(), value.end(), [](wchar_t c) { return c >= L'0' && c <= L'9'; }))
                rows.push_back(std::stoull(value));
        }
        if (rows.size() < 3) return 0;
        bool ascending = true, descending = true;
        for (size_t i = 1; i < rows.size(); i++) { ascending &= rows[i - 1] <= rows[i]; descending &= rows[i - 1] >= rows[i]; }
        return ascending && !descending ? 1 : descending && !ascending ? -1 : 0;
    }
    void resources() {
        PROCESS_MEMORY_COUNTERS_EX memory{}; memory.cb = sizeof memory;
        GetProcessMemoryInfo(process.hProcess, reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&memory), sizeof memory);
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
        QueryInformationJobObject(job.value, JobObjectExtendedLimitInformation, &limits, sizeof limits, nullptr);
        std::cout << "{\"event\":\"resources\",\"privateBytes\":" << memory.PrivateUsage << ",\"workingSetBytes\":" << memory.WorkingSetSize << ",\"peakJobCommitBytes\":" << limits.PeakJobMemoryUsed << ",\"gdiObjects\":" << GetGuiResources(process.hProcess, GR_GDIOBJECTS) << ",\"userObjects\":" << GetGuiResources(process.hProcess, GR_USEROBJECTS) << "}\n" << std::flush;
    }
    void elements() {
        resources();
        com_ptr<IUIAutomation> automation;
        com_ptr<IUIAutomationElement> root;
        require(uia_root(automation, root), "open UIA root");
        com_ptr<IUIAutomationCondition> condition;
        automation->CreateTrueCondition(condition.put());
        com_ptr<IUIAutomationElementArray> children;
        check_hresult(root->FindAll(TreeScope_Descendants, condition.get(), children.put()));
        int length = 0;
        children->get_Length(&length);
        POINT origin{};
        ClientToScreen(hwnd, &origin);
        for (int i = 0; i < length; i++) {
            com_ptr<IUIAutomationElement> e;
            children->GetElement(i, e.put());
            BSTR name = nullptr, id = nullptr;
            CONTROLTYPEID type = 0;
            RECT r{};
            e->get_CurrentName(&name); e->get_CurrentAutomationId(&id); e->get_CurrentControlType(&type); e->get_CurrentBoundingRectangle(&r);
            if (r.right > r.left && r.bottom > r.top)
                std::cout << "{\"event\":\"element\",\"name\":" << json(utf8(name ? name : L"")) << ",\"id\":" << json(utf8(id ? id : L"")) << ",\"type\":" << type << ",\"rect\":[" << r.left - origin.x << ',' << r.top - origin.y << ',' << r.right - origin.x << ',' << r.bottom - origin.y << "]}\n";
            SysFreeString(name); SysFreeString(id);
        }
    }
};

static int distance(const unsigned char* a, const unsigned char* b) { return std::max({abs(a[0] - b[0]), abs(a[1] - b[1]), abs(a[2] - b[2])}); }

struct Mask {
    std::vector<size_t> points;
    std::vector<int> tolerance;
    Image target;
    Area area;
    Mask(const Image& a, const Image& b, const Image* other, Area crop, const Image* otherStable = nullptr, int stride = 3, int contrast = 18, size_t minimum = 80, int border = 0) : target(b), area(crop) {
        require(a.w == b.w && a.h == b.h, "reference geometry changed");
        require(crop.x >= 0 && crop.y >= 0 && crop.x + crop.w <= b.w && crop.y + crop.h <= b.h, "reference crop out of bounds");
        for (int y = crop.y; y < crop.y + crop.h; y += stride)
            for (int x = crop.x; x < crop.x + crop.w; x += stride) {
                size_t p = (size_t(y) * b.w + x) * 4;
                if (border && y >= crop.y + border && y < crop.y + crop.h - border) continue;
                const bool edge = x + 2 < b.w && distance(&b.pixels[p], &b.pixels[p + 8]) >= 20;
                const int delta = other ? distance(&b.pixels[p], &other->pixels[p]) : 255;
                if (distance(&a.pixels[p], &b.pixels[p]) <= 6 && (!otherStable || distance(&other->pixels[p], &otherStable->pixels[p]) <= 6) && (other ? delta >= contrast : edge)) {
                    points.push_back(p);
                    tolerance.push_back(other ? std::clamp(int(delta * .4), 1, 10) : 10);
                }
            }
        require(points.size() >= minimum, "insufficient distinct, stable content pixels");
    }
    double match(const Image& image) const {
        if (image.w != target.w || image.h != target.h) return 0.;
        size_t good[5]{}, total[5]{};
        for (size_t i = 0; i < points.size(); i++) {
            auto p = points[i];
            int y = int(p / 4) / target.w;
            int band = std::min(4, (y - area.y) * 5 / area.h);
            total[band]++;
            good[band] += distance(&image.pixels[p], &target.pixels[p]) <= tolerance[i];
        }
        double ratio = 1.;
        for (int i = 0; i < 5; i++) if (total[i] >= 2) ratio = std::min(ratio, double(good[i]) / total[i]);
        return ratio;
    }
    bool filled(const Image& image) const {
        if (image.w != target.w || image.h != target.h) return false;
        // Check content across the entire viewport, including both edges and
        // the bottom. Numeric glyphs may change; blank or partially drawn
        // regions must not pass on the strength of a small matching crop.
        for (int by = 0; by < 6; by++) for (int bx = 0; bx < 8; bx++) {
            int expected = 0, actual = 0;
            const int x0 = bx * target.w / 8, x1 = (bx + 1) * target.w / 8;
            const int y0 = by * target.h / 6, y1 = (by + 1) * target.h / 6;
            for (int y = y0; y + 2 < y1; y += 3) for (int x = x0; x + 2 < x1; x += 3) {
                size_t p = (size_t(y) * target.w + x) * 4;
                expected += std::min(distance(&target.pixels[p], &target.pixels[p + 8]), distance(&target.pixels[p], &target.pixels[p + target.w * 8])) >= 25;
                actual += std::min(distance(&image.pixels[p], &image.pixels[p + 8]), distance(&image.pixels[p], &image.pixels[p + image.w * 8])) >= 25;
            }
            if (expected >= 12 && actual < 2) return false;
        }
        return true;
    }
};

struct ContentStructure {
    struct Point { size_t offset; unsigned signature; unsigned band; };
    int width, height;
    std::vector<Point> points;
    static unsigned edges(const Image& image, size_t p, int threshold = 18) {
        return (distance(&image.pixels[p], &image.pixels[p + 8]) >= threshold ? 1u : 0u)
            | (distance(&image.pixels[p], &image.pixels[p + size_t(image.w) * 8]) >= threshold ? 2u : 0u);
    }
    ContentStructure(const Image& a, const Image& b, Area area, const Image* other = nullptr, Area movingGrid = {}, const std::vector<Area>& excluded = {}) : width(b.w), height(b.h) {
        require(a.w == b.w && a.h == b.h, "content geometry changed");
        require(area.x >= 0 && area.y >= 0 && area.w > 2 && area.h > 2 && area.x + area.w <= b.w && area.y + area.h <= b.h, "content crop out of bounds");
        for (int y = area.y; y + 2 < area.y + area.h; y += 2) for (int x = area.x; x + 2 < area.x + area.w; x += 2) {
            if (std::any_of(excluded.begin(), excluded.end(), [&](Area r) { return x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h; })) continue;
            // Native Task Manager scrolls vertical grid lines with history.
            // Horizontal lines still verify that the graph body was drawn.
            const bool scrolling = x >= movingGrid.x && x < movingGrid.x + movingGrid.w && y >= movingGrid.y && y < movingGrid.y + movingGrid.h;
            const unsigned directions = scrolling ? 2u : 3u;
            const size_t p = (size_t(y) * b.w + x) * 4;
            const auto signature = edges(b, p) & directions;
            if (signature && (edges(a, p) & directions) == signature && (!other || (edges(*other, p) & signature) != signature))
                points.push_back({p, signature, unsigned(std::min(5, (y - area.y) * 6 / area.h))});
        }
        require(points.size() >= 50, "insufficient stable body structure");
    }
    double match(const Image& image) const {
        if (image.w != width || image.h != height) return 0.;
        size_t good[6]{}, total[6]{};
        for (auto point : points) { total[point.band]++; good[point.band] += (edges(image, point.offset, 10) & point.signature) == point.signature; }
        double ratio = 1.;
        for (int i = 0; i < 6; i++) if (total[i] >= 8) ratio = std::min(ratio, double(good[i]) / total[i]);
        return ratio;
    }
};

struct GraphContent {
    Area plot;
    std::vector<int> rows;
    static double horizontal(const Image& image, Area plot, int y) {
        int count = 0, total = 0;
        for (int x = plot.x + 4; x < plot.x + plot.w - 4; x += 4) {
            const auto p = (size_t(y) * image.w + x) * 4;
            total++;
            count += distance(&image.pixels[p], &image.pixels[p + size_t(image.w) * 8]) >= 10;
        }
        return total ? double(count) / total : 0.;
    }
    GraphContent(const Image& a, const Image& b, Area area) : plot(area) {
        for (int y = plot.y + 3; y + 3 < plot.y + plot.h; y++) if (horizontal(a, plot, y) >= .7 && horizontal(b, plot, y) >= .7) rows.push_back(y);
        require(rows.size() >= 6, "reference graph grid is incomplete");
    }
    bool match(const Image& image) const {
        return std::all_of(rows.begin(), rows.end(), [&](int y) { return horizontal(image, plot, y) >= .65; }) && curve_pixels_present(image);
    }
    bool curve_pixels_present(const Image& image) const {
        size_t count = 0;
        for (int y = plot.y + 3; y < plot.y + plot.h - 3; y++) for (int x = plot.x + 3; x < plot.x + plot.w - 3; x++) {
            const auto* p = &image.pixels[(size_t(y) * image.w + x) * 4];
            count += p[0] >= 140 && p[1] >= 120 && int(p[0]) - p[2] >= 35 && int(p[1]) - p[2] >= 25;
            if (count >= 16) return true;
        }
        return false;
    }
};

struct TableContent {
    int width, height, rowHeight;
    Area body;
    std::vector<Area> cells;
    static int text_lines(const Image& image, Area cell) {
        int lines = 0;
        for (int y = cell.y + 2; y < cell.y + cell.h - 2; y++) {
            bool ink = false;
            for (int x = cell.x + 3; x + 2 < cell.x + cell.w - 3; x++) {
                const auto p = (size_t(y) * image.w + x) * 4;
                const auto bright = [&](size_t i) { return std::min({image.pixels[i], image.pixels[i + 1], image.pixels[i + 2]}) >= 72; };
                if ((bright(p) || bright(p + 4) || bright(p + 8)) && std::max(distance(&image.pixels[p], &image.pixels[p + 4]), distance(&image.pixels[p], &image.pixels[p + 8])) >= 18) { ink = true; break; }
            }
            lines += ink;
        }
        return lines;
    }
    TableContent(const Image& image, Area crop, bool native, Area offset, std::vector<std::pair<int, int>> customColumns = {}, int dpi = 96, const std::vector<Area>& actualRowsClient = {})
        : width(image.w), height(image.h), rowHeight(row_height_px(native ? 25 : 30, dpi)), body(crop) {
        const std::vector<std::pair<int, int>> columns = !customColumns.empty()
            ? customColumns
            : (native
                ? std::vector<std::pair<int, int>>{{dip_px(80, dpi), dip_px(115, dpi)}, {dip_px(195, dpi), dip_px(50, dpi)}, {dip_px(425, dpi), dip_px(40, dpi)}, {dip_px(465, dpi), dip_px(80, dpi)}}
                : std::vector<std::pair<int, int>>{{dip_px(65, dpi), dip_px(382, dpi)}, {dip_px(447, dpi), dip_px(60, dpi)}, {dip_px(507, dpi), dip_px(70, dpi)}, {dip_px(577, dpi), dip_px(94, dpi)}});
        std::vector<Area> rowsFrame;
        if (actualRowsClient.size() >= 3) {
            for (auto r : actualRowsClient) {
                const int fy = r.y + offset.y;
                if (fy >= body.y - 2 && fy + int(r.h * .7) <= body.y + body.h + 2)
                    rowsFrame.push_back({body.x, std::max(body.y, fy), body.w, std::min(r.h, body.y + body.h - std::max(body.y, fy))});
            }
        }
        if (rowsFrame.size() < 3) rowsFrame = fallback_rows(body, native ? 25 : 30, dpi);
        int possible = 0;
        for (const auto& row : rowsFrame) for (auto column : columns) {
            Area cell{column.first + offset.x, row.y, column.second, row.h};
            if (cell.x + cell.w > width) cell.w = std::max(0, width - cell.x);
            possible++;
            require(cell.x >= 0 && cell.w >= 12 && cell.x + cell.w <= width && cell.y >= 0 && cell.y + cell.h <= height, "table cell is outside the captured frame");
            if (text_lines(image, cell) >= 4) cells.push_back(cell);
        }
        require(possible > 0 && cells.size() >= size_t(possible * .75), "reference table counters are incomplete");
    }
    double match(const Image& image) const {
        if (image.w != width || image.h != height) return 0.;
        size_t present = 0;
        for (auto cell : cells) present += text_lines(image, cell) >= 4;
        return double(present) / cells.size();
    }
};

static size_t curve_pixels(const Image& image, Area plot) {
    size_t count = 0;
    for (int y = plot.y + 2; y < plot.y + plot.h - 2; y++)
        for (int x = plot.x + 2; x < plot.x + plot.w - 2; x++) {
            const auto* p = &image.pixels[(size_t(y) * image.w + x) * 4];
            count += p[0] >= 140 && p[1] >= 120 && int(p[0]) - p[2] >= 35 && int(p[1]) - p[2] >= 25;
        }
    return count;
}
static double changed(const Image& a, const Image& b, Area area, int contrast = 20) {
    if (a.w != b.w || a.h != b.h) return 1.;
    int count = 0, different = 0;
    const int y0 = std::max(0, area.y), y1 = std::min(a.h, area.y + area.h);
    const int x0 = std::max(0, area.x), x1 = std::min(a.w, area.x + area.w);
    for (int y = y0; y < y1; y += 3) for (int x = x0; x < x1; x += 3) {
        size_t p = (size_t(y) * a.w + x) * 4;
        count++;
        different += distance(&a.pixels[p], &b.pixels[p]) >= contrast;
    }
    return count ? double(different) / count : 0.;
}
static bool band_populated(const Image& image, Area band, int threshold = 14) {
    int hEdges = 0, vEdges = 0;
    const int y0 = std::max(0, band.y), y1 = std::min(image.h - 2, band.y + band.h);
    const int x0 = std::max(0, band.x), x1 = std::min(image.w - 2, band.x + band.w);
    for (int y = y0; y < y1; y += 3) for (int x = x0; x < x1; x += 3) {
        const size_t p = (size_t(y) * image.w + x) * 4, q = p + size_t(image.w) * 8;
        hEdges += distance(&image.pixels[p], &image.pixels[p + 8]) >= threshold;
        vEdges += distance(&image.pixels[p], &image.pixels[q]) >= threshold;
    }
    return hEdges >= 18 && vEdges >= 18;
}
// Unified first-visible detector for page switches in both applications:
// source page structure has disappeared, content pane clearly differs from the
// pre-click frame, and at least three vertical bands of the target content pane
// display rendered content that was not left over from the source frame.
static bool page_visible(const Image& before, const Image& image, const Mask& sourceMask, Area targetPane) {
    if (image.w != before.w || image.h != before.h || targetPane.w <= 0 || targetPane.h <= 0) return false;
    if (sourceMask.match(image) >= .65) return false;
    if (changed(before, image, targetPane, 20) < .05) return false;
    int activeBands = 0;
    for (int b = 0; b < 5; b++) {
        const int y0 = targetPane.y + b * targetPane.h / 5;
        const int y1 = targetPane.y + (b + 1) * targetPane.h / 5;
        const Area band{targetPane.x, y0, targetPane.w, y1 - y0};
        if (band_populated(image, band) && changed(before, image, band, 16) >= .02) activeBands++;
    }
    return activeBands >= 3;
}

static Image settled(Application& app, unsigned ms = 700) {
    const auto deadline = now() + ms * 10000LL;
    auto image = app.capture.latest();
    while (now() < deadline) { pause(4); image = app.capture.latest(); }
    return image;
}
static void native_pid_ascending(Application& app) {
    if (!app.is_native()) return;
    const auto pid = app.header_area(L"PID", app.px_area({195, 105, 50, 25}));
    for (int attempt = 0; attempt < 2 && app.pid_order() != 1; attempt++) {
        app.click_px(pid.x + pid.w / 2, pid.y + pid.h / 2);
        settled(app, 350);
    }
    require(app.pid_order() == 1, "native PID order did not become ascending");
}
static Image await_match(Application& app, const Mask& mask, long long began, unsigned timeout = 30000, double threshold = .985, const Image* before = nullptr, Area body = {}, std::function<bool(const Image&)> semantic = {}, int changeContrast = 20, unsigned confirmationMs = 120, Image* firstVisible = nullptr, std::function<bool(const Image&)> visibleCheck = {}) {
    if (firstVisible) *firstVisible = {};
    double best = 0.;
    unsigned headers = 0, content = 0, replies = 0;
    while (now() - began < timeout * 10000LL) {
        const auto remaining = (timeout * 10000LL - (now() - began)) / 10000LL;
        auto image = app.capture.next(unsigned(std::clamp(remaining + 500, 1000LL, static_cast<long long>(timeout))));
        if (image.time < began) continue;
        if (firstVisible && !firstVisible->w && visibleCheck && visibleCheck(image)) *firstVisible = image;
        const auto matched = mask.match(image);
        best = std::max(best, matched);
        if (matched < threshold) continue;
        headers++;
        if ((before && changed(*before, image, body, changeContrast) <= .003) || !(semantic ? semantic(image) : mask.filled(image))) continue;
        content++;
        if (!app.responsive()) continue;
        replies++;
        if (!confirmationMs) {
            if (firstVisible && !firstVisible->w) *firstVisible = image;
            return image;
        }
        auto confirmed = settled(app, confirmationMs);
        if (mask.match(confirmed) >= threshold && (semantic ? semantic(confirmed) : mask.filled(confirmed)) && app.responsive()) {
            if (firstVisible && !firstVisible->w) *firstVisible = image;
            return image;
        }
    }
    std::cerr << "best target match " << best << "; headers=" << headers << " content=" << content << " replies=" << replies << "\n";
    throw std::runtime_error("target content did not fully match before timeout");
}
static void measurement(const std::string& operation, long long began, const Image& image, double matched, const Image* visible = nullptr) {
    static unsigned serial = 0;
    const unsigned id = ++serial;
    const std::string base = "sample-" + std::to_string(GetCurrentProcessId()) + "-" + std::to_string(id) + "-" + operation;
    const std::string path = artifact(base + ".png");
    png(wide(path), image);
    require(image.time >= began, "capture timestamp predates input");
    std::string extra;
    if (visible && visible->w) {
        require(visible->time >= began && visible->time <= image.time, "visible timestamp out of range");
        const std::string visiblePath = artifact(base + "-visible.png");
        png(wide(visiblePath), *visible);
        std::ostringstream out;
        out << ",\"visibleMs\":" << double(visible->time - began) / 10000. << ",\"visibleFrame\":" << json(visiblePath);
        extra = out.str();
    }
    PERFORMANCE_INFORMATION info{}; info.cb = sizeof info;
    require(GetPerformanceInfo(&info, sizeof info), "read measurement process count");
    std::cout << "{\"event\":\"measurement\",\"operation\":" << json(operation) << ",\"ms\":" << double(image.time - began) / 10000. << extra << ",\"matched\":" << matched << ",\"processCount\":" << info.ProcessCount << ",\"frame\":" << json(path) << "}\n" << std::flush;
}

static std::vector<std::pair<int, int>> process_columns(const Application& app, bool native) {
    if (native) {
        const auto name = app.header_area(L"Name", app.px_area({16, 105, 179, 25}));
        const auto pid = app.header_area(L"PID", app.px_area({195, 105, 50, 25}));
        const auto cpu = app.header_area(L"CPU", app.px_area({425, 105, 40, 25}));
        const auto mem = app.header_area(L"Memory", app.px_area({465, 105, 80, 25}));
        const int nameX = std::max(app.px(65), name.x + app.px(28));
        const int nameW = std::max(app.px(60), pid.x - nameX - app.px(4));
        return {{nameX, nameW}, {pid.x, pid.w}, {cpu.x, cpu.w}, {mem.x, mem.w}};
    }
    const auto name = app.header_area(L"Name", app.px_area({13, 229, 520, 48}));
    const auto pid = app.header_area(L"PID", app.px_area({533, 229, 64, 48}));
    const auto cpu = app.header_area(L"CPU", app.px_area({597, 229, 64, 48}));
    const auto mem = app.header_area(L"Memory", app.px_area({661, 229, 80, 48}));
    const int nameX = std::max(app.px(55), name.x + app.px(44));
    const int nameW = std::max(app.px(120), pid.x - nameX - app.px(4));
    return {{nameX, nameW}, {pid.x, pid.w}, {cpu.x, cpu.w}, {mem.x, mem.w}};
}

static void benchmark(Application& app, std::istringstream& command) {
    app.finalReady = {};
    std::string label;
    int dipAx, dipAy, dipBx, dipBy, n;
    Area dipCrop;
    command >> label >> dipAx >> dipAy >> dipBx >> dipBy >> dipCrop.x >> dipCrop.y >> dipCrop.w >> dipCrop.h >> n;
    require(bool(command) && n > 0 && n <= 30 && (label == "sort" || label == "cpu" || label == "svc" || label == "row"), "invalid benchmark command");
    const bool native = app.is_native();
    const bool sorting = label == "sort", selectingRow = label == "row", switchingCpu = label == "cpu", switchingSvc = label == "svc";
    const int dpi = app.dpi();
    int ax = app.px(dipAx), ay = app.px(dipAy), bx = app.px(dipBx), by = app.px(dipBy);
    Area bodyClient = app.px_area(dipCrop);

    if (switchingCpu || switchingSvc) {
        const auto navA = app.nav_area(native ? L"Details" : L"Processes", {ax - app.px(16), ay - app.px(12), app.px(32), app.px(24)});
        const auto navB = app.nav_area(switchingCpu ? L"Performance" : L"Services", {bx - app.px(16), by - app.px(12), app.px(32), app.px(24)});
        ax = navA.x + navA.w / 2; ay = navA.y + navA.h / 2;
        bx = navB.x + navB.w / 2; by = navB.y + navB.h / 2;
    } else if (sorting) {
        if (native) (void)app.pid_order();
        const auto pid = app.header_area(L"PID", app.px_area(native ? Area{195, 105, 50, 25} : Area{533, 229, 64, 48}));
        ax = bx = pid.x + pid.w / 2;
        ay = by = pid.y + pid.h / 2;
    } else if (selectingRow) {
        native_pid_ascending(app);
        const auto pid = app.header_area(L"PID", app.px_area(native ? Area{195, 105, 50, 25} : Area{533, 229, 64, 48}));
        const auto preRows = app.table_rows(bodyClient, pid);
        if (preRows.size() >= 4) {
            ay = preRows[1].y + preRows[1].h / 2;
            by = preRows[3].y + preRows[3].h / 2;
        } else {
            const int stride = row_height_px(native ? 25 : 30, dpi);
            ay = bodyClient.y + stride + stride / 2;
            by = bodyClient.y + 3 * stride + stride / 2;
        }
    }

    if (sorting) {
        // The pointer arrives with the first header click, and the hover timer
        // that arrival starts can show the column tooltip after that click.
        // It covers part of the indicator crop in the first reference only;
        // the measured clicks never see it. Toggle twice (an even count keeps
        // the order) so the references match a pointer resting on the header.
        for (int i = 0; i < 2; i++) {
            app.click_px(ax, ay);
            app.wait_content();
            settled(app, std::max(1500u, GetDoubleClickTime() + 100));
        }
    }
    app.click_px(ax, ay);
    if (selectingRow) app.neutral();
    else app.wait_content();
    if (!sorting && !selectingRow) { native_pid_ascending(app); app.neutral(); }
    auto a = settled(app, selectingRow ? 1200 : 2500);
    auto aa = settled(app, 500);
    const auto pidHeader = app.header_area(L"PID", app.px_area(native ? Area{195, 105, 50, 25} : Area{533, 229, 64, 48}));
    const auto cols = process_columns(app, native);
    const auto rowsA = app.table_rows(bodyClient, pidHeader);
    if (rowsA.size() >= 3) {
        const int bottom = bodyClient.y + bodyClient.h;
        bodyClient.y = rowsA.front().y;
        bodyClient.h = std::max(app.px(200), bottom - bodyClient.y);
    }
    int orderA = sorting ? app.sort_direction(aa) : 0;

    app.click_px(bx, by);
    if (selectingRow) app.neutral();
    else { app.wait_content(); if (!sorting) app.neutral(); }
    auto b = settled(app, selectingRow ? 1200 : 2500);
    auto bb = settled(app, 500);
    int orderB = sorting ? app.sort_direction(bb) : 0;
    const std::string prefix = artifact(std::to_string(GetCurrentProcessId()) + "-" + label);
    png(wide(prefix + "-a.png"), aa); png(wide(prefix + "-b.png"), bb);
    if (sorting) require(orderA && orderB && orderA != orderB, "sort indicator did not change");

    const int rowH = row_height_px(native ? 25 : 30, dpi);
    const int rowTop = (selectingRow && rowsA.size() >= 4) ? rowsA[1].y : std::min(ay, by) - rowH / 2;
    const int rowBottom = (selectingRow && rowsA.size() >= 4) ? (rowsA[3].y + rowsA[3].h) : (std::max(ay, by) + (rowH + 1) / 2);
    const Area rowBox{native ? app.px(52) : app.px(13), rowTop, native ? app.px(190) : std::min(app.px(260), std::max(app.px(160), pidHeader.x + pidHeader.w - app.px(13))), std::max(rowH * 2, rowBottom - rowTop)};
    const auto region = app.frame_area(
        sorting ? (native ? Area{ax - app.px(32), std::max(0, ay - app.px(22)), app.px(72), app.px(43)} : Area{pidHeader.x + app.px(6), pidHeader.y + pidHeader.h - app.px(30), std::max(app.px(20), pidHeader.w - app.px(12)), app.px(22)}) :
        selectingRow ? rowBox :
        (native ? app.px_area({65, 61, 200, 35}) : Area{app.px(20), pidHeader.y + pidHeader.h - app.px(22), app.px(120), app.px(18)})
    );
    const auto body = app.frame_area(bodyClient);
    TableContent tableA(aa, body, native, app.frame_area({}), cols, dpi, rowsA);
    require(tableA.match(a) == 1., "reference table has missing cells");
    const auto svcBody = app.frame_area(native ? bodyClient : app.px_area({dipCrop.x, 140, dipCrop.w, 580}));
    const auto cpuPane = app.frame_area(native ? app.px_area({60, 115, 1160, 680}) : app.px_area({16, 110, 1200, 646}));
    const auto destination =
        (sorting || selectingRow) ? region :
        switchingSvc ? Area{svcBody.x, svcBody.y, app.px(120), svcBody.h} :
        app.frame_area(native ? app.px_area({286, 115, 240, 42}) : app.px_area({294, 113, 240, 42}));
    const bool compareOther = sorting || selectingRow || switchingSvc;
    const int maskContrast = selectingRow ? 12 : 18;
    const size_t minPixels = sorting ? 6 : selectingRow ? 40 : switchingSvc ? 15 : 10;
    Mask ma(a, aa, compareOther ? &bb : nullptr, region, compareOther ? &b : nullptr, 1, maskContrast, minPixels),
         mb(b, bb, compareOther ? &aa : nullptr, destination, compareOther ? &a : nullptr, 1, maskContrast, minPixels);
    const auto top = app.frame_area({pidHeader.x, pidHeader.y + pidHeader.h + app.px(2), pidHeader.w, app.px(native ? 75 : 90)});
    std::unique_ptr<Mask> ascending;
    if (sorting) ascending = std::make_unique<Mask>(orderA == 1 ? a : b, orderA == 1 ? aa : bb, orderA == 1 ? &bb : &aa, top, orderA == 1 ? &b : &a, 1, 18, 10);
    const auto plot = app.frame_area(native ? app.px_area({288, 173, 928, 437}) : app.px_area({294, 216, 904, 246}));
    const auto curveReference = switchingCpu ? std::min(curve_pixels(b, plot), curve_pixels(bb, plot)) : 0;
    app.resources();
    require(!switchingCpu || curveReference >= 16, "reference CPU graph has no visible data curve");
    std::unique_ptr<TableContent> tableB;
    std::unique_ptr<ContentStructure> structureB;
    std::shared_ptr<GraphContent> nativeGraph;
    if (sorting || selectingRow) tableB = std::make_unique<TableContent>(bb, body, native, app.frame_area({}), cols, dpi, rowsA);
    else if (switchingSvc) structureB = std::make_unique<ContentStructure>(b, bb, svcBody, &aa);
    else {
        std::vector<Area> excluded;
        if (native) {
            nativeGraph = std::make_shared<GraphContent>(b, bb, plot);
            for (auto r : {Area{50, 130, 208, 668}, Area{288, 654, 205, 31}, Area{288, 705, 205, 29}, Area{288, 756, 205, 42}})
                excluded.push_back(app.frame_area(app.px_area(r)));
            excluded.push_back(plot);
        }
        structureB = std::make_unique<ContentStructure>(b, bb, body, &aa, Area{}, excluded);
    }
    const auto matchesA = [&](const Image& image) {
        return tableA.match(image) == 1. && (!switchingSvc || ma.filled(image)) && (!sorting || (orderA == 1 ? ascending->match(image) > .98 : ascending->match(image) < .6));
    };
    const auto matchesB = [&](const Image& image) {
        if (sorting) return tableB->match(image) == 1. && (orderB == 1 ? ascending->match(image) > .98 : ascending->match(image) < .6);
        if (selectingRow) return tableB->match(image) == 1. && mb.filled(image);
        return structureB->match(image) >= .90 && (!switchingSvc || mb.filled(image)) && (!nativeGraph || nativeGraph->match(image)) && (curveReference < 16 || curve_pixels(image, plot) >= 16);
    };
    const double threshold = .985;
    std::cout << "{\"event\":\"reference\",\"a\":" << json(prefix + "-a.png") << ",\"b\":" << json(prefix + "-b.png") << ",\"pixelsA\":" << ma.points.size() << ",\"pixelsB\":" << mb.points.size() << ",\"threshold\":" << threshold << ",\"directionA\":" << orderA << ",\"directionB\":" << orderB << ",\"dpi\":" << dpi << ",\"rowsA\":" << rowsA.size() << ",\"doubleClickMs\":" << GetDoubleClickTime() << "}\n" << std::flush;
    const std::string nameA = sorting ? (orderA == 1 ? "sort-up" : "sort-down") : label + "-a";
    const std::string nameB = sorting ? (orderB == 1 ? "sort-up" : "sort-down") : label + "-b";
    const Area changeArea = selectingRow ? region : body;
    const int changeContrast = selectingRow ? 12 : 20;
    const bool recordPageVisible = switchingCpu || switchingSvc;
    const Area targetPaneA = body;
    const Area targetPaneB = switchingSvc ? svcBody : cpuPane;
    try {
        for (int i = 0; i < n; i++) {
            auto before = app.capture.latest(); app.capture.drain();
            auto began = app.click_px(ax, ay);
            if (selectingRow) app.neutral();
            Image visibleA;
            auto out = await_match(app, ma, began, 30000, threshold, &before, changeArea, matchesA, changeContrast, 120,
                recordPageVisible ? &visibleA : nullptr,
                recordPageVisible ? std::function<bool(const Image&)>([&](const Image& img) { return page_visible(before, img, mb, targetPaneA); }) : std::function<bool(const Image&)>{});
            measurement(nameA, began, out, ma.match(out), recordPageVisible ? &visibleA : nullptr);
            settled(app, std::max(1000u, GetDoubleClickTime() + 100));

            before = app.capture.latest(); app.capture.drain();
            began = app.click_px(bx, by);
            if (selectingRow) app.neutral();
            Image visibleB;
            auto outB = await_match(app, mb, began, 30000, threshold, &before, changeArea, matchesB, changeContrast, 120,
                recordPageVisible ? &visibleB : nullptr,
                recordPageVisible ? std::function<bool(const Image&)>([&](const Image& img) { return page_visible(before, img, ma, targetPaneB); }) : std::function<bool(const Image&)>{});
            measurement(nameB, began, outB, mb.match(outB), recordPageVisible ? &visibleB : nullptr);
            settled(app, std::max(1000u, GetDoubleClickTime() + 100));
        }
    } catch (...) {
        auto last = app.capture.latest();
        std::cerr << "body scores " << tableA.match(last) << ',' << ((sorting || selectingRow) ? tableB->match(last) : structureB->match(last)) << "; ascending " << (ascending ? ascending->match(last) : -1) << "; curve " << curve_pixels(last, plot) << '/' << curveReference << "\n";
        png(wide(artifact("failed-body.png")), last);
        throw;
    }
    if (sorting || selectingRow) app.finalReady = [table = *tableB](const Image& image) { return table.match(image) == 1.; };
    else app.finalReady = [structure = *structureB, nativeGraph, curveReference, plot](const Image& image) { return structure.match(image) >= .90 && (!nativeGraph || nativeGraph->match(image)) && (curveReference < 16 || curve_pixels(image, plot) >= 16); };
}

static void lifecycle(Application& app, std::istringstream& command) {
    app.finalReady = {};
    std::string mode;
    int dipAx, dipAy, dipBx, dipBy, n;
    Area dipCrop;
    command >> mode >> dipAx >> dipAy >> dipBx >> dipBy >> dipCrop.x >> dipCrop.y >> dipCrop.w >> dipCrop.h >> n;
    require(bool(command) && n > 0 && n <= 15, "invalid lifecycle command");
    const bool native = app.is_native();
    const int dpi = app.dpi();
    int ax = app.px(dipAx), ay = app.px(dipAy), bx = app.px(dipBx), by = app.px(dipBy);
    Area bodyClient = app.px_area(dipCrop);

    const auto nav = app.nav_area(native ? L"Details" : L"Processes", {ax - app.px(16), ay - app.px(12), app.px(32), app.px(24)});
    ax = nav.x + nav.w / 2; ay = nav.y + nav.h / 2;
    const auto searchEdit = app.search_area(app.px_area(native ? Area{396, 10, 416, 32} : Area{469, 14, 326, 20}));
    bx = searchEdit.x + searchEdit.w / 2; by = searchEdit.y + searchEdit.h / 2;
    const Area searchPill = native
        ? Area{std::max(0, searchEdit.x - app.px(8)), std::max(0, searchEdit.y - app.px(4)), searchEdit.w + app.px(16), searchEdit.h + app.px(8)}
        : Area{std::max(0, searchEdit.x - app.px(35)), std::max(0, searchEdit.y - app.px(8)), searchEdit.w + app.px(48), searchEdit.h + app.px(18)};
    const Area searchUnderline{searchPill.x + 1, std::max(0, searchPill.y + searchPill.h - app.px(12)), std::max(app.px(100), searchPill.w - 4), app.px(14)};

    native_pid_ascending(app);
    app.click_px(ax, ay);
    settled(app, 500);
    const auto pidHeader = app.header_area(L"PID", app.px_area(native ? Area{195, 105, 50, 25} : Area{533, 229, 64, 48}));
    const auto cols = process_columns(app, native);
    const auto rows = app.table_rows(bodyClient, pidHeader);
    if (rows.size() >= 3) {
        const int bottom = bodyClient.y + bodyClient.h;
        bodyClient.y = rows.front().y;
        bodyClient.h = std::max(app.px(200), bottom - bodyClient.y);
    }
    app.focus_search_px(bx, by, searchUnderline);
    // Under heavy machine load the target can take seconds to show the focus or
    // the typed space: sample each reference pair until the search pill holds
    // still (a blinking caret stays below the 1 % limit) and, after typing,
    // differs from the empty field.
    const auto pill = app.frame_area(searchPill);
    const auto hold = [&](Image& first, Image& second, const Image* before) {
        const auto deadline = now() + 15000 * 10000LL;
        do { first = settled(app); second = settled(app, 300); }
        while (now() < deadline && (changed(first, second, pill, 6) > .01 || (before && changed(*before, second, pill, 18) < .02)));
    };
    Image a, aa, b, bb;
    hold(a, aa, nullptr);
    app.input_space();
    hold(b, bb, &aa);
    const std::string prefix = artifact(std::to_string(GetCurrentProcessId()) + "-" + mode);
    png(wide(prefix + "-a.png"), aa); png(wide(prefix + "-b.png"), bb);
    const auto region = app.frame_area(bodyClient);
    Mask complete(a, aa, nullptr, app.frame_area(native ? Area{app.px(65), pidHeader.y, app.px(420), pidHeader.h} : Area{app.px(20), pidHeader.y + pidHeader.h - app.px(22), app.px(120), app.px(18)}), nullptr, 1, 18, 10);
    TableContent coverage(aa, region, native, app.frame_area({}), cols, dpi, rows);
    const auto bodyReady = [&](const Image& image) { return coverage.match(image) == 1.; };
    const auto focus = app.frame_area(searchPill);
    Mask selected(b, bb, &aa, focus, &a, 1, 18, 80), cleared(a, aa, &bb, focus, &b, 1, 18, 80);
    auto erased = app.input_space(true);
    await_match(app, cleared, erased, 15000, .985, nullptr, {}, bodyReady);
    try {
        for (int i = 0; i < n; i++) {
            app.click_px(ax, ay); settled(app);
            long long began;
            if (mode == "cold") { app.stop(); pause(1000); began = app.launch(); }
            else if (mode == "resident") {
                if (native) ShowWindow(app.hwnd, SW_MINIMIZE);
                else {
                    PostMessageW(app.hwnd, WM_CLOSE, 0, 0);
                    const auto hiddenBy = now() + 80000000LL;
                    while (IsWindow(app.hwnd) && IsWindowVisible(app.hwnd) && now() < hiddenBy) { app.capture.latest(); pause(10); }
                    require(IsWindow(app.hwnd) && !IsWindowVisible(app.hwnd), "close-to-tray did not hide the main window");
                }
                pause(2000); app.capture.drain(); began = app.reopen();
            } else {
                require(mode == "restore", "unknown lifecycle mode");
                ShowWindow(app.hwnd, SW_MINIMIZE);
                pause(2000); app.capture.drain(); began = now(); ShowWindowAsync(app.hwnd, SW_RESTORE);
            }
            // Probe input immediately after the first complete frame. Confirm the
            // final response afterwards, so the stability hold does not inflate it.
            auto image = await_match(app, complete, began, 15000, .985, nullptr, {}, bodyReady, 20, 0);
            measurement(mode + "-visible", began, image, complete.match(image));
            app.activate(); app.foreground(); app.focus_search_px(bx, by, searchUnderline);
            auto input = app.input_space();
            image = await_match(app, selected, input, 15000, .985, nullptr, {}, bodyReady);
            measurement(mode + "-ready", began, image, selected.match(image));
            std::cout << "{\"event\":\"input-ack\",\"operation\":" << json(mode) << ",\"ms\":" << double(image.time - input) / 10000. << "}\n" << std::flush;
            erased = app.input_space(true);
            await_match(app, cleared, erased, 15000, .985, nullptr, {}, bodyReady);
            settled(app, 500);
        }
    } catch (...) {
        std::cerr << "body coverage " << coverage.match(app.capture.latest()) << "\n";
        throw;
    }
    app.finalReady = [coverage](const Image& image) { return coverage.match(image) == 1.; };
}

int wmain(int argc, wchar_t** argv) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    if (argc == 2 && std::wstring(argv[1]) == L"--selftest") {
        try {
            require(AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
                "probe process is not Per-Monitor V2 DPI aware");
            require(dip_px(CLIENT_WIDTH_DIP, 96) == 1240 && dip_px(CLIENT_HEIGHT_DIP, 96) == 800, "96 DPI client dimensions changed");
            require(dip_px(CLIENT_WIDTH_DIP, 120) == 1550 && dip_px(CLIENT_HEIGHT_DIP, 120) == 1000, "120 DPI (125%) client dimensions did not scale to 1550x1000");
            require(dip_px(CLIENT_WIDTH_DIP, 144) == 1860 && dip_px(CLIENT_HEIGHT_DIP, 144) == 1200, "144 DPI (150%) client dimensions did not scale to 1860x1200");
            const Area leftCol = dip_area({13, 229, 520, 48}, 120), rightCol = dip_area({533, 229, 64, 48}, 120);
            require(leftCol.x + leftCol.w == rightCol.x && leftCol.h == 60, "adjacent DIP areas developed a rounding gap at 125%");

            // Row rounding & drift-free row index at 125% (37.5 -> 38 px, 31.25 -> 31 px).
            require(row_height_px(30, 120) == 38 && row_height_px(25, 120) == 31, "125% row heights did not round to integer pixels");
            const auto argusRows125 = fallback_rows({20, 348, 1500, 1140}, 30, 120);
            const auto nativeRows125 = fallback_rows({75, 163, 1450, 930}, 25, 120);
            require(argusRows125.size() == 30 && nativeRows125.size() == 30, "unexpected 125% row count");
            for (int k = 0; k < 30; k++) {
                const int ay = argusRows125[k].y + argusRows125[k].h / 2;
                const int ny = nativeRows125[k].y + nativeRows125[k].h / 2;
                require(row_index_at({}, 348, 38, ay) == k, "fallback Argus row index drifted at 125%");
                require(row_index_at({}, 163, 31, ny) == k, "fallback Native row index drifted at 125%");
                require(row_index_at(argusRows125, 348, 38, ay) == k, "UIA Argus row index lookup failed");
                require(row_index_at(nativeRows125, 163, 31, ny) == k, "UIA Native row index lookup failed");
            }
            std::vector<Area> mixedUiaRows;
            int cursorY = 348;
            for (int k = 0; k < 24; k++) { const int h = (k % 2 == 0) ? 37 : 38; mixedUiaRows.push_back({20, cursorY, 1500, h}); cursorY += h; }
            for (int k = 0; k < 24; k++)
                require(row_index_at(mixedUiaRows, 348, 38, mixedUiaRows[k].y + mixedUiaRows[k].h / 2) == k, "alternating UIA row rectangles drifted");

            Image full{120, 120, 0, std::vector<unsigned char>(120 * 120 * 4, 24)};
            for (int band = 0; band < 6; band++) for (int column = 0; column < 4; column++)
                for (int y = band * 20 + 4; y < band * 20 + 14; y++) for (int x = column * 25 + 8; x < column * 25 + 18; x++)
                    for (int c = 0; c < 3; c++) full.pixels[(size_t(y) * 120 + x) * 4 + c] = 220;
            ContentStructure expected(full, full, {0, 0, 120, 120});
            auto blank = full; std::fill(blank.pixels.begin(), blank.pixels.end(), static_cast<unsigned char>(24));
            auto partial = full; std::fill(partial.pixels.begin() + 120 * 20 * 4, partial.pixels.end(), static_cast<unsigned char>(24));
            auto shaded = full; for (auto& channel : shaded.pixels) if (channel == 220) channel = 180;
            require(expected.match(full) == 1., "complete body was rejected");
            require(expected.match(blank) < .90, "blank body was accepted");
            require(expected.match(partial) < .90, "header-only body was accepted");
            require(expected.match(shaded) == 1., "stable body structure depended on absolute color");
            auto grid = blank, shifted = blank, verticalOnly = blank;
            for (int y = 0; y < 120; y++) for (int x = 0; x < 120; x++) for (int c = 0; c < 3; c++) {
                const auto p = (size_t(y) * 120 + x) * 4 + c;
                if (x % 30 == 10 || y % 30 == 10) grid.pixels[p] = 80;
                if (x % 30 == 14 || y % 30 == 10) shifted.pixels[p] = 80;
                if (x % 30 == 14) verticalOnly.pixels[p] = 80;
            }
            ContentStructure gridShape(grid, grid, {0, 0, 120, 120}, nullptr, {0, 0, 120, 120});
            require(gridShape.match(shifted) >= .90, "scrolling grid lines were treated as fixed content");
            require(gridShape.match(verticalOnly) < .90, "missing horizontal graph structure was accepted");
            auto border = blank;
            for (int y = 0; y < 120; y++) for (int x = 0; x < 120; x++) if (!x || !y || x == 119 || y == 119) { auto* p = &border.pixels[(size_t(y) * 120 + x) * 4]; p[0] = 240; p[1] = 200; p[2] = 50; }
            require(curve_pixels(border, {0, 0, 120, 120}) == 0, "graph border was counted as data");
            for (int x = 20; x < 100; x++) { auto* p = &border.pixels[(size_t(60) * 120 + x) * 4]; p[0] = 240; p[1] = 200; p[2] = 50; }
            require(curve_pixels(border, {0, 0, 120, 120}) >= 16, "visible curve was rejected");
            for (int x = 20; x < 100; x++) for (auto* image : {&grid, &shifted, &verticalOnly}) { auto* p = &image->pixels[(size_t(60) * 120 + x) * 4]; p[0] = 240; p[1] = 200; p[2] = 50; }
            GraphContent graph(grid, grid, {0, 0, 120, 120});
            require(graph.match(shifted), "a scrolling graph was rejected");
            require(!graph.match(verticalOnly), "a graph with missing horizontal lines was accepted");

            const auto rectangle = [](Image& image, Area area, unsigned char color) {
                for (int y = std::max(0, area.y); y < std::min(image.h, area.y + area.h); y++)
                    for (int x = std::max(0, area.x); x < std::min(image.w, area.x + area.w); x++)
                        for (int c = 0; c < 3; c++) image.pixels[(size_t(y) * image.w + x) * 4 + c] = color;
            };
            Image table{600, 150, 0, std::vector<unsigned char>(600 * 150 * 4, 24)};
            for (int y = 0; y < 150; y += 25) for (int x : {90, 205, 435, 475}) rectangle(table, {x, y + 5, 9, 10}, 220);
            TableContent counters(table, {60, 0, 500, 150}, true, {});
            auto updated = table; rectangle(updated, {465, 0, 80, 150}, 24);
            for (int y = 0; y < 150; y += 25) rectangle(updated, {487, y + 5, 15, 10}, 220);
            require(counters.match(updated) == 1., "changing numeric glyphs were rejected");
            auto dimmed = table; rectangle(dimmed, {425, 0, 40, 150}, 38);
            for (int y = 0; y < 150; y += 25) rectangle(dimmed, {435, y + 5, 9, 10}, 88);
            require(counters.match(dimmed) == 1., "dimmed zero-counter glyphs were rejected");
            auto missing = updated; rectangle(missing, {465, 125, 80, 25}, 24);
            rectangle(missing, {487, 136, 10, 2}, 220);
            require(counters.match(missing) < 1., "a missing counter displayed as a dash was accepted");
            rectangle(missing, {60, 100, 500, 50}, 24);
            require(counters.match(missing) < 1., "a partially painted table was accepted");

            // 125% DPI TableContent validation (31 px rounded rows, 125%-scaled 3 px dash still rejected).
            Image table125{750, 186, 0, std::vector<unsigned char>(750 * 186 * 4, 24)};
            for (int r = 0; r < 6; r++) for (int x : {112, 256, 542, 595}) rectangle(table125, {x, r * 31 + 6, 11, 12}, 210);
            TableContent counters125(table125, {75, 0, 625, 186}, true, {}, {}, 120);
            require(counters125.match(table125) == 1., "125% rounded-row table was rejected");
            auto dash125 = table125; rectangle(dash125, {581, 5 * 31, 100, 31}, 24); rectangle(dash125, {600, 5 * 31 + 14, 12, 3}, 210);
            require(counters125.match(dash125) < 1., "125% dash placeholder was accepted as complete counter");

            Image chevUp{20, 20, 0, std::vector<unsigned char>(20 * 20 * 4, 24)}, chevDown = chevUp;
            for (int d = 0; d < 5; d++) {
                rectangle(chevUp, {10 - d, 4 + d, 1, 1}, 220); rectangle(chevUp, {10 + d, 4 + d, 1, 1}, 220);
                rectangle(chevDown, {10 - d, 12 - d, 1, 1}, 220); rectangle(chevDown, {10 + d, 12 - d, 1, 1}, 220);
            }
            require(chevron_direction(chevUp, {2, 2, 15, 15}) == 1, "ascending chevron was not recognized");
            require(chevron_direction(chevDown, {2, 2, 15, 15}) == -1, "descending chevron was not recognized");
            auto rowA = table, rowB = table, rowHovered = table;
            rectangle(rowA, {52, 25, 190, 25}, 60); for (int x : {90, 205}) rectangle(rowA, {x, 30, 9, 10}, 220);
            rectangle(rowB, {52, 75, 190, 25}, 60); for (int x : {90, 205}) rectangle(rowB, {x, 80, 9, 10}, 220);
            rowHovered = rowA; rectangle(rowHovered, {52, 75, 190, 25}, 44); for (int x : {90, 205}) rectangle(rowHovered, {x, 80, 9, 10}, 220);
            Mask selectA(rowA, rowA, &rowB, {52, 25, 190, 75}, &rowB, 1, 12, 40), selectB(rowB, rowB, &rowA, {52, 25, 190, 75}, &rowA, 1, 12, 40);
            require(selectA.match(rowA) == 1. && selectB.match(rowB) == 1., "selected row mask rejected matching state");
            require(selectA.match(rowB) < .1 && selectB.match(rowA) < .1, "selected row mask accepted opposite row");
            require(selectA.match(table) < .1 && selectA.match(rowHovered) < .5, "selected row mask accepted unselected or hovered row");

            // Page-switch visible vs ready validation (including 32-DIP / 40-px horizontal entrance slide).
            Image pageA{400, 260, 0, std::vector<unsigned char>(400 * 260 * 4, 24)}, pageB = pageA, enteringB = pageA, blankSwitch = pageA;
            for (int gx = 24; gx < 110; gx += 12) rectangle(pageA, {gx, 46, 6, 12}, 220);
            for (int r = 0; r < 5; r++) for (int gx = 30; gx < 360; gx += 45) rectangle(pageA, {gx, 72 + r * 36, 14, 10}, 200);
            auto tickA = pageA;
            rectangle(tickA, {210, 72, 14, 10}, 24); rectangle(tickA, {214, 72, 14, 10}, 205);
            auto tornSwitch = pageA;
            rectangle(tornSwitch, {0, 40, 400, 110}, 24);
            for (int gx = 150; gx < 250; gx += 14) rectangle(pageB, {gx, 46, 8, 14}, 235);
            for (int b = 0; b < 5; b++) for (int gx = 50; gx < 330; gx += 28) rectangle(pageB, {gx, 76 + b * 36, 10, 12}, 190);
            for (int gx = 150; gx < 250; gx += 14) rectangle(enteringB, {gx + 40, 46, 8, 14}, 235);
            for (int b = 0; b < 5; b++) for (int gx = 50; gx < 330; gx += 28) rectangle(enteringB, {gx + 40, 76 + b * 36, 10, 12}, 190);
            Mask maskPageA(pageA, pageA, nullptr, {20, 42, 110, 22}, nullptr, 1, 18, 10);
            Mask maskPageB(pageB, pageB, nullptr, {145, 42, 120, 24}, nullptr, 1, 18, 10);
            const Area pane{20, 65, 360, 185};
            require(!page_visible(pageA, pageA, maskPageA, pane), "unchanged source page triggered visible");
            require(!page_visible(pageA, tickA, maskPageA, pane), "source page live counter tick triggered visible");
            require(!page_visible(pageA, blankSwitch, maskPageA, pane), "blank transition frame triggered visible");
            require(!page_visible(pageA, tornSwitch, maskPageA, pane), "partially cleared source frame triggered visible");
            require(page_visible(pageA, enteringB, maskPageA, pane) && maskPageB.match(enteringB) < .985, "sliding entrance frame was not detected as visible before ready");
            require(page_visible(pageA, pageB, maskPageA, pane) && maskPageB.match(pageB) == 1., "settled target frame failed visible or ready");

            std::cout << "content validation: Per-Monitor V2 DPI scaling, drift-free rounded/UIA row indices, tables, chevrons, row selection, visible/ready page transitions and graph structure passed\n";
            return 0;
        } catch (const std::exception& error) { std::cerr << error.what() << '\n'; return 1; }
    }
    if (argc == 4 && std::wstring(argv[1]) == L"--display") {
        if (!benchmark_vm()) return 2;
        DWORD sessionId = 0; ProcessIdToSessionId(GetCurrentProcessId(), &sessionId); if (!sessionId) return 2;
        const int width = _wtoi(argv[2]), height = _wtoi(argv[3]);
        if (width < 1280 || width > 4096 || height < 800 || height > 2560) return 2;
        DEVMODEW mode{}; mode.dmSize = sizeof mode;
        for (DWORD i = 0; EnumDisplaySettingsW(nullptr, i, &mode); i++)
            if (mode.dmPelsWidth == DWORD(width) && mode.dmPelsHeight == DWORD(height) && mode.dmBitsPerPel == 32) {
                const auto result = ChangeDisplaySettingsExW(nullptr, &mode, nullptr, CDS_UPDATEREGISTRY, nullptr);
                std::cout << "{\"displayResult\":" << result << "}\n";
                return result == DISP_CHANGE_SUCCESSFUL ? 0 : 1;
            }
        std::cerr << "Requested display mode is unavailable\n";
        return 1;
    }
    if (argc == 3 && std::wstring(argv[1]) == L"--dpi-scale") {
        if (!benchmark_vm()) return 2;
        DWORD sessionId = 0; ProcessIdToSessionId(GetCurrentProcessId(), &sessionId); if (!sessionId) return 2;
        const int step = _wtoi(argv[2]);
        if (step < -8 || step > 8) return 2;
        const BOOL ok = SystemParametersInfoW(0x009F, static_cast<UINT>(step), nullptr, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE);
        std::cout << "{\"dpiScaleUpdated\":" << (ok ? "true" : "false") << ",\"step\":" << step << ",\"dpi\":" << primary_monitor_dpi() << "}\n";
        return ok ? 0 : 1;
    }
    if (argc == 3 && std::wstring(argv[1]) == L"--idle") {
        if (!benchmark_vm()) return 2;
        Handle parent{OpenProcess(SYNCHRONIZE, FALSE, wcstoul(argv[2], nullptr, 10))};
        if (!parent.value) return 1;
        SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
        WaitForSingleObject(parent.value, 900000);
        return 0;
    }
    if (argc == 2 && std::wstring(argv[1]) == L"--system") {
        PERFORMANCE_INFORMATION info{}; info.cb = sizeof info;
        require(GetPerformanceInfo(&info, sizeof info), "read system counts");
        Handle token;
        require(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token.value), "read own token");
        TOKEN_ELEVATION elevation{}; DWORD length = 0;
        GetTokenInformation(token.value, TokenElevation, &elevation, sizeof elevation, &length);
        SYSTEM_INFO cpu{}; GetNativeSystemInfo(&cpu);
        const wchar_t* os = L"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
        DWORD ubr = 0, size = sizeof ubr, sessionId = 0;
        ProcessIdToSessionId(GetCurrentProcessId(), &sessionId);
        DEVMODEW mode{}; mode.dmSize = sizeof mode;
        EnumDisplaySettingsW(nullptr, ENUM_CURRENT_SETTINGS, &mode);
        RegGetValueW(HKEY_LOCAL_MACHINE, os, L"UBR", RRF_RT_REG_DWORD, nullptr, &ubr, &size);
        const int liveDpi = primary_monitor_dpi();
        const int deskW = mode.dmPelsWidth ? int(mode.dmPelsWidth) : GetSystemMetrics(SM_CXSCREEN);
        const int deskH = mode.dmPelsHeight ? int(mode.dmPelsHeight) : GetSystemMetrics(SM_CYSCREEN);
        std::cout << "{\"benchmarkVm\":" << (benchmark_vm() ? "true" : "false")
            << ",\"processes\":" << info.ProcessCount
            << ",\"threads\":" << info.ThreadCount
            << ",\"availableBytes\":" << info.PhysicalAvailable * info.PageSize
            << ",\"totalBytes\":" << info.PhysicalTotal * info.PageSize
            << ",\"elevated\":" << (elevation.TokenIsElevated ? "true" : "false")
            << ",\"windowsRelease\":" << json(registry_text(os, L"DisplayVersion"))
            << ",\"windowsBuild\":" << json(registry_text(os, L"CurrentBuildNumber") + "." + std::to_string(ubr))
            << ",\"cpu\":" << json(registry_text(L"HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0", L"ProcessorNameString"))
            << ",\"gpu\":" << json(primary_gpu_name())
            << ",\"logicalProcessors\":" << cpu.dwNumberOfProcessors
            << ",\"sessionId\":" << sessionId
            << ",\"desktopPixels\":[" << deskW << ',' << deskH << "]"
            << ",\"dpi\":" << liveDpi
            << ",\"refreshHz\":" << mode.dmDisplayFrequency
            << ",\"displayModes\":[";
        std::vector<std::pair<DWORD, DWORD>> modes;
        for (DWORD i = 0; EnumDisplaySettingsW(nullptr, i, &mode); i++) if (mode.dmBitsPerPel == 32) {
            auto dimensions = std::make_pair(mode.dmPelsWidth, mode.dmPelsHeight);
            if (std::find(modes.begin(), modes.end(), dimensions) == modes.end()) {
                if (!modes.empty()) std::cout << ',';
                std::cout << '[' << dimensions.first << ',' << dimensions.second << ']';
                modes.push_back(dimensions);
            }
        }
        std::cout << "]}\n";
        return 0;
    }
    int argBase = 2;
    bool allowPhysical = false;
    if (argc >= 5 && std::wstring(argv[1]) == L"--interactive-desktop" && std::wstring(argv[2]) == L"--allow-physical-machine") {
        allowPhysical = true;
        argBase = 3;
    }
    if (argc < argBase + 2 || std::wstring(argv[1]) != L"--interactive-desktop") {
        std::fprintf(stderr, "Explicit --interactive-desktop authorization is required.\n");
        return 2;
    }
    try {
        require(AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
            "probe process must run with Per-Monitor V2 DPI awareness");
        require(allowPhysical || benchmark_vm(), "This benchmark runs only inside the dedicated QEMU virtual machine");
        require(SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) != 0, "set probe priority");
        require(SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) != 0, "keep display awake during measurement");
        init_apartment(apartment_type::multi_threaded);
        if (argc >= argBase + 3) outputRoot = utf8(argv[argBase + 2]);
        Application app;
        app.executable = argv[argBase];
        app.arguments = argv[argBase + 1];
        app.launch();
        RECT client{};
        GetClientRect(app.hwnd, &client);
        const auto offset = app.frame_area({});
        std::cout << "{\"event\":\"launched\",\"probePid\":" << GetCurrentProcessId() << ",\"dpi\":" << app.dpi() << ",\"clientPixels\":[" << client.right << ',' << client.bottom << "],\"clientDip\":[" << CLIENT_WIDTH_DIP << ',' << CLIENT_HEIGHT_DIP << "],\"frameOffset\":[" << offset.x << ',' << offset.y << "]}\n" << std::flush;
        std::string line;
        while (std::getline(std::cin, line)) {
            std::istringstream command(line);
            std::string kind;
            command >> kind;
            if (kind == "stop") { app.finish_display(); break; }
            try {
                if (kind == "wait") { unsigned ms; command >> ms; pause(ms); app.wait_content(); }
                else if (kind == "elements") { png(wide(artifact("last-window.png")), settled(app, 1000)); app.elements(); }
                else if (kind == "capture") { std::string path; std::getline(command, path); png(wide(path.substr(1)), settled(app, 50)); }
                else if (kind == "click") { int dipX, dipY; command >> dipX >> dipY; app.finalReady = {}; app.click_px(app.px(dipX), app.px(dipY)); }
                else if (kind == "bench") benchmark(app, command);
                else if (kind == "lifecycle") lifecycle(app, command);
                else throw std::runtime_error("unknown benchmark command");
            } catch (...) { app.finish_display(); throw; }
            std::cout << "{\"event\":\"complete\",\"command\":" << json(line) << "}\n" << std::flush;
        }
    } catch (const hresult_error& e) { std::cerr << "HRESULT " << std::hex << unsigned(e.code().value) << "\n"; return 1; }
    catch (const std::exception& e) { std::cerr << e.what() << "\n"; return 1; }
    return 0;
}
