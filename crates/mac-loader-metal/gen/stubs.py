#!/usr/bin/env python3
"""Writes src/d3d12/stubs.rs: every method of every D3D12 and DXGI interface the Metal backend's objects implement.

A COM object written with windows-rs's `#[implement]` has to implement each `_Impl` trait of its interface chain in
full: ID3D12Device14 alone is fifteen traits and some two hundred methods, of which a milestone needs a handful. So
this script writes them all. A method the object has itself (a function of the same name in an `impl Device { ... }`
block of the crate's own files, with the trait's signature) is called; the rest answer as the real API does when it
cannot (E_NOTIMPL, a null or zero result) and log their name once (`stub::missing`).

Run it from anywhere after giving an object a new method, or a new interface:

    python3 crates/mac-loader-metal/gen/stubs.py

It reads the vendored windows crate (third_party/windows) for the traits' signatures.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(CRATE))
GRAPHICS = os.path.join(ROOT, "third_party", "windows", "src", "Windows", "Win32", "Graphics")
SOURCES = {
    ("Win32", "Graphics", "Direct3D12"): os.path.join(GRAPHICS, "Direct3D12", "mod.rs"),
    ("Win32", "Graphics", "Dxgi"): os.path.join(GRAPHICS, "Dxgi", "mod.rs"),
}

# Each object: its Rust struct and its interface chain, base first (the struct's `#[implement]` names the last).
OBJECTS = [
    ("Factory", ["IDXGIObject", "IDXGIFactory", "IDXGIFactory1", "IDXGIFactory2", "IDXGIFactory3", "IDXGIFactory4",
                 "IDXGIFactory5", "IDXGIFactory6"]),
    ("Adapter", ["IDXGIObject", "IDXGIAdapter", "IDXGIAdapter1", "IDXGIAdapter2", "IDXGIAdapter3", "IDXGIAdapter4"]),
    ("SwapChain", ["IDXGIObject", "IDXGIDeviceSubObject", "IDXGISwapChain", "IDXGISwapChain1", "IDXGISwapChain2",
                   "IDXGISwapChain3", "IDXGISwapChain4"]),
    ("Device", ["ID3D12Object", "ID3D12Device"] + ["ID3D12Device%d" % i for i in range(1, 15)]),
    ("Queue", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12CommandQueue"]),
    ("Fence", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12Fence", "ID3D12Fence1"]),
    ("Allocator", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12CommandAllocator"]),
    ("CommandList", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12CommandList", "ID3D12GraphicsCommandList"]
     + ["ID3D12GraphicsCommandList%d" % i for i in range(1, 8)]),
    ("DescriptorHeap", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12DescriptorHeap"]),
    ("Resource", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12Resource", "ID3D12Resource1",
                  "ID3D12Resource2"]),
    ("Heap", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12Pageable", "ID3D12Heap", "ID3D12Heap1"]),
    ("RootSignature", ["ID3D12Object", "ID3D12DeviceChild", "ID3D12RootSignature"]),
]
# Still to come: ("Output", ["IDXGIObject", "IDXGIOutput", ..., "IDXGIOutput6"]) with the screen's modes and HDR.

# What a method no object defines answers, by interface and name, where the plain failure would be wrong: names and
# private data are accepted and dropped (the GPU layer names everything it makes), and every child gives its device.
DEFAULTS = {
    ("ID3D12Object", "SetName"): "Ok(())",
    ("ID3D12Object", "SetPrivateData"): "Ok(())",
    ("ID3D12Object", "SetPrivateDataInterface"): "Ok(())",
    ("ID3D12Object", "GetPrivateData"): "Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())",
    ("ID3D12DeviceChild", "GetDevice"): "crate::d3d12::query(&self.device, riid, ppvdevice)",
    ("IDXGIObject", "SetPrivateData"): "Ok(())",
    ("IDXGIObject", "SetPrivateDataInterface"): "Ok(())",
    ("IDXGIObject", "GetPrivateData"): "Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_FOUND.into())",
    ("IDXGIObject", "GetParent"): "Err(windows::Win32::Foundation::E_NOINTERFACE.into())",
}


def traits():
    """Every `_Impl` trait's methods, by interface: (name, parameters, return type) with full paths."""
    found = {}
    for module, path in SOURCES.items():
        text = open(path).read()
        # A trait that adds no method is one line: `pub trait ID3D12Pageable_Impl: ID3D12DeviceChild_Impl {}`.
        for m in re.finditer(r"^pub trait (\w+)_Impl: [^{\n]*\{\}$", text, re.M):
            found[m.group(1)] = []
        for m in re.finditer(r"^pub trait (\w+)_Impl: [^{]*\{\n(.*?)^\}", text, re.S | re.M):
            methods = []
            for line in m.group(2).splitlines():
                line = line.strip()
                if not line:
                    continue
                mm = re.match(r"fn (\w+)\(&self(?:, (.*))?\)(?: -> (.*))?;$", line)
                if not mm:
                    sys.exit("cannot read %s: %s" % (m.group(1), line))
                params = qualify(mm.group(2) or "", module)
                ret = qualify(mm.group(3) or "", module)
                methods.append((mm.group(1), params, ret))
            found[m.group(1)] = methods
    return found


def qualify(text, module):
    """Paths relative to the vendored module (`super::super::Foundation::HWND`, `Common::DXGI_FORMAT`) made full."""

    def full(m):
        supers = m.group(1).count("super::")
        rest = m.group(2)
        base = list(module[: len(module) - supers])
        return "windows::" + "::".join(base) + "::" + rest

    text = re.sub(r"\b((?:super::)+)((?:\w+::)*\w+)", full, text)

    def child(m):
        return "windows::" + "::".join(module) + "::" + m.group(1)

    # A child module of the vendored one (`Common::`), not a crate (`windows_core::`, `core::`, `windows::`).
    return re.sub(r"(?<![\w:])((?!windows_core::|core::|windows::)[A-Z]\w*::\w+)", child, text)


def own_methods():
    """The methods each struct defines itself, from `impl Struct {` blocks in the crate's sources."""
    own = {}
    for folder, _, files in os.walk(os.path.join(CRATE, "src")):
        for f in files:
            if not f.endswith(".rs") or f == "stubs.rs":
                continue
            text = open(os.path.join(folder, f)).read()
            for m in re.finditer(r"^impl (\w+) \{\n(.*?)^\}", text, re.S | re.M):
                names = re.findall(r"^    (?:pub(?:\(\w+\))? )?(?:unsafe )?fn (\w+)\(", m.group(2), re.M)
                own.setdefault(m.group(1), set()).update(names)
    return own


def argument_names(params):
    """The parameter names of a signature's parameter list (types may hold commas inside `<>`)."""
    names, depth, current = [], 0, ""
    for ch in params:
        if ch in "<(":
            depth += 1
        elif ch in ">)":
            depth -= 1
        if ch == "," and depth == 0:
            names.append(current)
            current = ""
        else:
            current += ch
    if current.strip():
        names.append(current)
    return [n.split(":")[0].strip() for n in names]


def failure(ret, name):
    """What a method not written yet returns: the API's own failure for its return type."""
    log = 'crate::d3d12::stub::missing("%s");' % name
    if not ret:
        return log
    if ret.startswith("windows_core::Result<"):
        return log + " Err(windows::Win32::Foundation::E_NOTIMPL.into())"
    if ret == "windows_core::HRESULT":
        return log + " windows::Win32::Foundation::E_NOTIMPL"
    if ret.startswith("*mut ") or ret.startswith("*const "):
        return log + " core::ptr::null_mut()"
    return log + " Default::default()"


def main():
    found = traits()
    own = own_methods()
    out = [
        "// Written by gen/stubs.py from the vendored windows crate's traits: do not edit; run the script again.",
        "//",
        "// Every method of every interface the Metal backend's objects implement. A method an object has itself",
        "// (the same name in an `impl` block of its own) is called; the rest answer as the API does when it cannot,",
        "// and log their name once.",
        "",
        "#![allow(non_snake_case, unused_variables, clippy::too_many_arguments, clippy::not_unsafe_ptr_arg_deref)]",
        "",
        "use windows::Win32::Graphics::Direct3D12::*;",
        "use windows::Win32::Graphics::Dxgi::*;",
        "",
        "use super::*;",
        "",
    ]
    counts = []
    for struct, chain in OBJECTS:
        written = 0
        stubbed = 0
        for iface in chain:
            if iface not in found:
                sys.exit("no trait %s_Impl in the vendored crate" % iface)
            methods = found[iface]
            if not methods:
                out.append("impl %s_Impl for %s_Impl {}" % (iface, struct))
                out.append("")
                continue
            out.append("impl %s_Impl for %s_Impl {" % (iface, struct))
            for name, params, ret in methods:
                sig = "fn %s(&self%s)%s" % (name, ", " + params if params else "", " -> " + ret if ret else "")
                if name in own.get(struct, ()):
                    args = ", ".join(["self"] + argument_names(params))
                    body = "%s::%s(%s)" % (struct, name, args)
                    written += 1
                elif (iface, name) in DEFAULTS:
                    body = DEFAULTS[(iface, name)]
                    written += 1
                else:
                    body = failure(ret, "%s::%s" % (iface, name))
                    stubbed += 1
                out.append("    %s {" % sig)
                out.append("        %s" % body)
                out.append("    }")
            out.append("}")
            out.append("")
        counts.append((struct, written, stubbed))
    out.append("/// Each object's methods: (struct, written or answered, not written yet), for the docs and the log.")
    out.append("pub(crate) const COUNTS: &[(&str, usize, usize)] = &[")
    for struct, written, stubbed in counts:
        out.append('    ("%s", %d, %d),' % (struct, written, stubbed))
    out.append("];")
    path = os.path.join(CRATE, "src", "d3d12", "stubs.rs")
    open(path, "w").write("\n".join(out) + "\n")
    for struct, written, stubbed in counts:
        print("%-15s %3d written, %3d not yet" % (struct, written, stubbed))


main()
