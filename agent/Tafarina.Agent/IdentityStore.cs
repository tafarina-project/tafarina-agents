using System.Runtime.Versioning;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace Tafarina.Agent;

/// <summary>Identité d'agent rendue par l'enrôlement (CFG-59) : ne sert qu'à déposer des rapports.</summary>
public sealed record AgentIdentity(int AgentId, string Secret)
{
    /// <summary>En-tête <c>Authorization: Agent &lt;id&gt;.&lt;secret&gt;</c>.</summary>
    public string Header => $"{AgentId}.{Secret}";

    /// <summary>Jamais le secret dans un journal (CFG-63).</summary>
    public override string ToString() => $"agent {AgentId}";
}

/// <summary>
/// Garde l'identité de l'agent (CFG-63) : sous Windows, chiffrée par DPAPI à la portée de la
/// machine ; sous Linux, dans un fichier lisible du seul compte de l'agent (0600).
/// </summary>
public sealed class IdentityStore(string path, string? legacyPath = null)
{
    private static readonly byte[] Entropy = "Tafarina agent d'inventaire"u8.ToArray();
    // ADR-0033 : l'identité écrite sous l'ancien nom du produit se relit, pour ne pas réenrôler chaque poste.
    private static readonly byte[] LegacyEntropy = "S-Aloha agent d'inventaire"u8.ToArray();

    public static string DefaultPath => OperatingSystem.IsWindows()
        ? System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "Tafarina", "Agent", "identity.dat")
        : "/var/lib/tafarina-agent/identity.json";

    /// <summary>Emplacement de l'identité avant le renommage (ADR-0033).</summary>
    public static string LegacyDefaultPath => OperatingSystem.IsWindows()
        ? System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "S-Aloha", "Agent", "identity.dat")
        : "/var/lib/saloha-agent/identity.json";

    public string FilePath => path;

    /// <summary>
    /// L'identité gardée. Absente à son emplacement, elle est cherchée à l'ancien (ADR-0033) ; trouvée
    /// là, ou chiffrée sous l'ancienne entropie, elle est réécrite à l'emplacement et sous l'entropie d'aujourd'hui.
    /// </summary>
    public AgentIdentity? Load()
    {
        if (File.Exists(path))
        {
            var (identity, legacy) = Read(path);
            if (identity is not null && legacy) TrySave(identity);
            return identity;
        }
        if (legacyPath is null || !File.Exists(legacyPath)) return null;
        var (found, _) = Read(legacyPath);
        if (found is not null) TrySave(found);
        return found;
    }

    private static (AgentIdentity? Identity, bool Legacy) Read(string file)
    {
        byte[] bytes;
        try { bytes = File.ReadAllBytes(file); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { return (null, false); }
        if (!OperatingSystem.IsWindows()) return (Parse(bytes), false);
        try { return (Parse(Unprotect(bytes, Entropy)), false); }
        catch (CryptographicException) { /* écrite avant le renommage : ancienne entropie */ }
        try { return (Parse(Unprotect(bytes, LegacyEntropy)), true); }
        catch (CryptographicException) { return (null, false); }
    }

    private static AgentIdentity? Parse(byte[] bytes)
    {
        try { return JsonSerializer.Deserialize<AgentIdentity>(bytes, JsonSerializerOptions.Web) is { AgentId: > 0, Secret.Length: > 0 } id ? id : null; }
        catch (JsonException) { return null; }
    }

    /// <summary>La reprise ne doit jamais empêcher l'agent de rapporter : un échec d'écriture laisse l'ancienne identité servir.</summary>
    private void TrySave(AgentIdentity identity)
    {
        try { Save(identity); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or CryptographicException) { }
    }

    public void Save(AgentIdentity identity)
    {
        Directory.CreateDirectory(System.IO.Path.GetDirectoryName(path)!);
        var bytes = JsonSerializer.SerializeToUtf8Bytes(identity, JsonSerializerOptions.Web);
        var temp = path + ".tmp";
        if (OperatingSystem.IsWindows())
        {
            File.WriteAllBytes(temp, Protect(bytes));
        }
        else
        {
            // Créé d'emblée en 0600 : le secret n'est jamais lisible d'un autre compte, même un instant.
            using var stream = new FileStream(temp, new FileStreamOptions
            {
                Mode = FileMode.Create, Access = FileAccess.Write, UnixCreateMode = UnixFileMode.UserRead | UnixFileMode.UserWrite,
            });
            stream.Write(bytes);
        }
        File.Move(temp, path, overwrite: true);
    }

    public void Delete()
    {
        if (File.Exists(path)) File.Delete(path);
    }

    [SupportedOSPlatform("windows")]
    private static byte[] Protect(byte[] data) => ProtectedData.Protect(data, Entropy, DataProtectionScope.LocalMachine);

    [SupportedOSPlatform("windows")]
    private static byte[] Unprotect(byte[] data, byte[] entropy) => ProtectedData.Unprotect(data, entropy, DataProtectionScope.LocalMachine);
}
