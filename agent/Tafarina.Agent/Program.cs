using System.Text.Json;
using Microsoft.Extensions.DependencyInjection;
using Microsoft.Extensions.Hosting;
using Microsoft.Extensions.Logging;
using Tafarina.Agent;
using Tafarina.Agent.Inventory;

// Agent d'inventaire de Tafarina (CFG-63, ADR-0026).
//   tafarina-agent [run]      service : un rapport au démarrage, puis à l'intervalle du périmètre
//   tafarina-agent once       un cycle (enrôlement au besoin, un rapport), pour vérifier l'installation
//   tafarina-agent inventory  affiche le rapport qui serait envoyé, sans rien envoyer
//   tafarina-agent version
// Options : --config <fichier> (sinon TAFARINA_AGENT_CONFIG, sinon l'emplacement par défaut),
//           --identity <fichier> (sinon TAFARINA_AGENT_IDENTITY).

var command = args.FirstOrDefault(a => !a.StartsWith("--")) ?? "run";
// ADR-0033 : l'ancienne variable (SALOHA_AGENT_…) reste lue quand la nouvelle est absente.
string Option(string name, string environment, string legacyEnvironment, string fallback)
{
    var at = Array.IndexOf(args, name);
    return at >= 0 && at + 1 < args.Length ? args[at + 1]
        : Environment.GetEnvironmentVariable(environment) is { Length: > 0 } fromEnv ? fromEnv
        : Environment.GetEnvironmentVariable(legacyEnvironment) is { Length: > 0 } fromLegacy ? fromLegacy : fallback;
}
var configPath = Option("--config", "TAFARINA_AGENT_CONFIG", "SALOHA_AGENT_CONFIG", AgentConfig.DefaultPath);
// Un agent mis à jour sans son installateur garde sa configuration à l'ancien emplacement (ADR-0033).
if (configPath == AgentConfig.DefaultPath && !File.Exists(configPath) && File.Exists(AgentConfig.LegacyDefaultPath)) configPath = AgentConfig.LegacyDefaultPath;
var identityPath = Option("--identity", "TAFARINA_AGENT_IDENTITY", "SALOHA_AGENT_IDENTITY", IdentityStore.DefaultPath);
// L'identité écrite à l'ancien emplacement par défaut est reprise une fois (ADR-0033).
IdentityStore Store() => new(identityPath, identityPath == IdentityStore.DefaultPath ? IdentityStore.LegacyDefaultPath : null);

switch (command)
{
    case "version":
        Console.WriteLine(AgentInfo.Version);
        return 0;

    case "inventory":
        Console.WriteLine(JsonSerializer.Serialize(PostInventory.Collect(), new JsonSerializerOptions(JsonSerializerOptions.Web) { WriteIndented = true }));
        return 0;

    case "once":
    {
        using var factory = LoggerFactory.Create(b => b.AddSimpleConsole(o => o.SingleLine = true));
        using var runner = new AgentRunner(configPath, Store(), PostInventory.Collect, new Schedule(),
            factory.CreateLogger("tafarina-agent"));
        var cycle = await runner.RunAsync(CancellationToken.None);
        if (!cycle.Reported && cycle.Next == TimeSpan.Zero) cycle = await runner.RunAsync(CancellationToken.None);
        return cycle.Reported ? 0 : 1;
    }

    case "run":
    {
        var builder = Host.CreateApplicationBuilder();
        builder.Services.AddWindowsService(o => o.ServiceName = "TafarinaAgent");
        builder.Services.AddSystemd();
        builder.Services.AddSingleton(new AgentPaths(configPath, identityPath));
        builder.Services.AddHostedService<AgentWorker>();
        await builder.Build().RunAsync();
        return 0;
    }

    default:
        Console.Error.WriteLine($"Commande inconnue : {command}. Attendu : run, once, inventory ou version.");
        return 2;
}
