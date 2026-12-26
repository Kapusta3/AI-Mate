using System;
using System.IO;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Threading.Tasks;

namespace AiMate;

public sealed class AiMateClient
{
    private readonly int port;
    private readonly string token;

    public AiMateClient(string? session = null)
    {
        using var file = JsonDocument.Parse(File.ReadAllText(session ??
            Environment.GetEnvironmentVariable("AI_MATE_SESSION") ?? ".ai-mate-session.json"));
        port = file.RootElement.GetProperty("port").GetInt32();
        token = file.RootElement.GetProperty("token").GetString()!;
    }

    public async Task<JsonElement> CallAsync(string method, object? parameters = null)
    {
        using var connection = new TcpClient();
        using var timeout = new System.Threading.CancellationTokenSource(TimeSpan.FromSeconds(15));
        await connection.ConnectAsync("127.0.0.1", port, timeout.Token);
        using var stream = connection.GetStream();
        var request = JsonSerializer.Serialize(new { v = 1, token, method, @params = parameters });
        await stream.WriteAsync(Encoding.UTF8.GetBytes(request + "\n"), timeout.Token);
        using var reader = new StreamReader(stream);
        using var response = JsonDocument.Parse(await reader.ReadLineAsync(timeout.Token)
            ?? throw new IOException("AI Mate closed the connection"));
        var error = response.RootElement.GetProperty("error");
        if (error.ValueKind != JsonValueKind.Null) throw new InvalidOperationException(error.ToString());
        return response.RootElement.GetProperty("result").Clone();
    }
}

